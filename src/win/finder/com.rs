//! Objects of our own that Windows can call. The macro of the `windows` crates for this wants to be a dependency of its
//! own; the little it would write stands here instead.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};

use windows::Win32::Foundation::{E_NOINTERFACE, E_POINTER, S_OK};
use windows::core::{ComObject, ComObjectInner, GUID, HRESULT, IUnknown, IUnknownImpl, Interface};

/// What an object has to say about itself: the interface it answers to, and the table of its functions.
pub trait Answers: Sized + 'static {
    type Face: Interface;
    fn table() -> &'static <Self::Face as Interface>::Vtable;
}

/// An object in the form Windows expects: the address of its functions comes first.
#[repr(C)]
pub struct Object<T: Answers> {
    table: *const <T::Face as Interface>::Vtable,
    count: AtomicU32,
    pub own: T,
}

/// Makes the object. It lives until the last one who holds it lets go.
pub fn object<T: Answers>(own: T) -> T::Face {
    let o = Box::new(Object { table: T::table(), count: AtomicU32::new(1), own });
    // The box begins with the address of a table for this very interface, and the one count is handed on.
    unsafe { T::Face::from_raw(Box::into_raw(o).cast()) }
}

impl<T: Answers> IUnknownImpl for Object<T> {
    type Impl = T;

    fn get_impl(&self) -> &T {
        &self.own
    }

    fn get_impl_mut(&mut self) -> &mut T {
        &mut self.own
    }

    fn into_inner(self) -> T {
        self.own
    }

    unsafe fn QueryInterface(&self, id: *const GUID, face: *mut *mut c_void) -> HRESULT {
        if id.is_null() || face.is_null() {
            return E_POINTER;
        }
        unsafe {
            if *id == T::Face::IID || *id == IUnknown::IID {
                self.AddRef();
                *face = (&raw const *self).cast_mut().cast();
                return S_OK;
            }
            *face = std::ptr::null_mut();
        }
        E_NOINTERFACE
    }

    fn AddRef(&self) -> u32 {
        self.count.fetch_add(1, Ordering::Relaxed) + 1
    }

    unsafe fn Release(this: *mut Self) -> u32 {
        unsafe {
            let left = (*this).count.fetch_sub(1, Ordering::AcqRel) - 1;
            if left == 0 {
                // Made by `object` as a box, and nobody holds it any more.
                drop(Box::from_raw(this));
            }
            left
        }
    }

    fn is_reference_count_one(&self) -> bool {
        self.count.load(Ordering::Acquire) == 1
    }

    unsafe fn GetTrustLevel(&self, _: *mut i32) -> HRESULT {
        E_NOINTERFACE
    }

    fn to_object(&self) -> ComObject<T>
    where
        T: ComObjectInner<Outer = Self>,
    {
        unreachable!("only the macro makes objects of that kind")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;
    use windows::Win32::UI::Shell::{IFileOperationProgressSink, IShellItem};

    #[test]
    fn an_object_goes_when_the_last_one_lets_go() {
        let kept = Rc::new(());
        let first = object(super::super::jobs::tests::Idle(kept.clone()));
        let second: IUnknown = first.cast().unwrap();
        assert!(first.cast::<IShellItem>().is_err(), "it does not pretend to be something else");
        let third: IFileOperationProgressSink = second.cast().unwrap();
        drop((first, second));
        assert_eq!(Rc::strong_count(&kept), 2);
        unsafe { third.ResetTimer().unwrap() };
        drop(third);
        assert_eq!(Rc::strong_count(&kept), 1);
    }
}
