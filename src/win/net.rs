//! What Windows knows about the connection of this computer. Nothing is sent anywhere: whether there is a way into the
//! internet Windows has found out by itself.

use std::sync::Mutex;
use std::sync::mpsc::Sender;
use std::time::Instant;

use windows::Win32::Foundation::*;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::NetworkManagement::Ndis::{IfOperStatusUp, NET_LUID_LH};
use windows::Win32::Networking::NetworkListManager::{INetworkListManager, NetworkListManager};
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR, SOCKADDR_IN, SOCKADDR_IN6};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::Registry::*;
use windows::core::{GUID, HSTRING, w};

use super::system;
use super::worker::Ask;
use crate::ui::net::{Link, Net, Patience, choose};

/// Shared by the threads that ask, so that both say the same.
static KNOWN: Mutex<Option<(Patience, Instant)>> = Mutex::new(None);

pub fn now() -> Net {
    let net = choose(&links(), system::wifi, internet());
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    let (patience, asked) = known.get_or_insert_with(|| (Patience::default(), Instant::now()));
    let dt = asked.elapsed().as_secs_f32();
    *asked = Instant::now();
    patience.judge(net, dt)
}

/// Tells the worker whenever Windows changes something about a connection.
pub fn watch(tell: Sender<Ask>) {
    // It is told for as long as Orchard runs: what is told is never taken back.
    let tell: &'static Sender<Ask> = Box::leak(Box::new(tell));
    let mut handle = HANDLE::default();
    let _ = unsafe { NotifyIpInterfaceChange(AF_UNSPEC, Some(changed), Some((&raw const *tell).cast()), false, &mut handle) };
}

unsafe extern "system" fn changed(tell: *const core::ffi::c_void, _: *const MIB_IPINTERFACE_ROW, _: MIB_NOTIFICATION_TYPE) {
    // This is the sender that `watch` has left behind.
    let tell = unsafe { &*(tell as *const Sender<Ask>) };
    let _ = tell.send(Ask::Network);
}

fn internet() -> bool {
    unsafe { CoCreateInstance::<_, INetworkListManager>(&NetworkListManager, None, CLSCTX_ALL) }.and_then(|m| unsafe { m.IsConnectedToInternet() }).is_ok_and(|v| v.as_bool())
}

const WIFI: u32 = IF_TYPE_IEEE80211;
/// The kinds of adapters that go into a wall or into a mast.
const WIRED: [u32; 3] = [IF_TYPE_ETHERNET_CSMACD, IF_TYPE_WWANPP, IF_TYPE_WWANPP2];
/// The bits in `InterfaceAndOperStatusFlags`: a device behind it, and a filter in front of another adapter.
const HARDWARE: u8 = 1;
const FILTER: u8 = 2;

fn links() -> Vec<Link> {
    let ways = ways();
    let mut found = Vec::new();
    unsafe {
        let mut table = std::ptr::null_mut();
        if GetIfTable2(&mut table) != NO_ERROR || table.is_null() {
            return found;
        }
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        for r in rows.iter().filter(|r| r.Type == WIFI || WIRED.contains(&r.Type)) {
            let flags = r.InterfaceAndOperStatusFlags._bitfield;
            let up = r.OperStatus == IfOperStatusUp;
            // Only what is up has to be looked at closely.
            let real = flags & HARDWARE != 0 && flags & FILTER == 0 && up && is_device(&r.InterfaceGuid);
            let way = ways.iter().find(|w| w.luid == luid(&r.InterfaceLuid));
            found.push(Link { wifi: r.Type == WIFI, real, up, gateway: way.is_some_and(|w| w.gateway), bare: way.is_none_or(|w| w.bare), metric: way.map_or(u32::MAX, |w| w.metric) });
        }
        FreeMibTable(table.cast());
    }
    found
}

fn luid(l: &NET_LUID_LH) -> u64 {
    // Every bit pattern is a number.
    unsafe { l.Value }
}

/// Whether an adapter is a device in the computer or on a cable. Some that exist only as a program claim to be one, but
/// where Windows keeps its devices those stand under a root of their own.
fn is_device(adapter: &GUID) -> bool {
    let key = HSTRING::from(format!("SYSTEM\\CurrentControlSet\\Control\\Network\\{{4D36E972-E325-11CE-BFC1-08002BE10318}}\\{{{adapter:?}}}\\Connection"));
    let mut buf = [0u16; 400];
    let mut size = size_of_val(&buf) as u32;
    let read = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, &key, w!("PnPInstanceId"), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut size)) };
    let id = String::from_utf16_lossy(&buf[..buf.iter().position(|c| *c == 0).unwrap_or(0)]).to_uppercase();
    // Without an answer the word of the adapter has to do.
    read.is_err() || is_hardware(&id)
}

fn is_hardware(id: &str) -> bool {
    !["ROOT\\", "SWD\\", "BTH\\", "{"].iter().any(|v| id.starts_with(v))
}

/// What an adapter has to do with the internet protocols.
struct Way {
    luid: u64,
    gateway: bool,
    bare: bool,
    metric: u32,
}

fn ways() -> Vec<Way> {
    let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER | GAA_FLAG_SKIP_FRIENDLY_NAME;
    let mut found = Vec::new();
    let mut size = 16 * 1024;
    // An adapter may come between the two calls: then there is a third one.
    for _ in 0..4 {
        let mut room = vec![0u64; size as usize / 8 + 1];
        let first = room.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        match WIN32_ERROR(unsafe { GetAdaptersAddresses(AF_UNSPEC.0 as u32, flags, None, Some(first), &mut size) }) {
            ERROR_BUFFER_OVERFLOW => continue,
            NO_ERROR => {}
            _ => break,
        }
        // The list and all it points to lie in `room`.
        let mut at = first as *const IP_ADAPTER_ADDRESSES_LH;
        while let Some(a) = unsafe { at.as_ref() } {
            let mut gateway = false;
            let mut g = a.FirstGatewayAddress;
            while let Some(one) = unsafe { g.as_ref() } {
                gateway |= is_somewhere(one.Address.lpSockaddr);
                g = one.Next;
            }
            let metric = if a.Ipv4Metric > 0 { a.Ipv4Metric } else { a.Ipv6Metric };
            found.push(Way { luid: luid(&a.Luid), gateway, bare: a.FirstUnicastAddress.is_null(), metric });
            at = a.Next;
        }
        break;
    }
    found
}

/// Whether it is an address and not only the place for one.
fn is_somewhere(a: *const SOCKADDR) -> bool {
    let Some(family) = (unsafe { a.as_ref() }).map(|a| a.sa_family) else { return false };
    // Windows tells by the family which of the two it has written there.
    match family {
        AF_INET => unsafe { (*(a as *const SOCKADDR_IN)).sin_addr.S_un.S_addr != 0 },
        AF_INET6 => unsafe { (*(a as *const SOCKADDR_IN6)).sin6_addr.u.Byte != [0; 16] },
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

    use super::*;

    #[test]
    fn programs_that_pass_for_adapters_are_known_by_where_windows_keeps_them() {
        for id in ["PCI\\VEN_8086&DEV_15F3\\3&11583659", "USB\\VID_0BDA&PID_8153\\1", "VMBUS\\{f8615163}"] {
            assert!(is_hardware(id), "{id}");
        }
        for id in ["ROOT\\NET\\0000", "ROOT\\VMS_MP\\0000", "SWD\\WINTUN\\{1}", "BTH\\MS_BTHPAN\\7"] {
            assert!(!is_hardware(id), "{id}");
        }
    }

    /// Nothing about names and addresses: those are nobody's business.
    /// `cargo test --profile quick --lib -- --ignored --nocapture how_this_computer_is_connected`
    #[test]
    #[ignore = "depends on the computer"]
    fn how_this_computer_is_connected() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let time = |what: &str, f: &mut dyn FnMut()| {
            let t = Instant::now();
            (0..20).for_each(|_| f());
            println!("{what:<28} {:.2} ms", t.elapsed().as_secs_f64() * 1000.0 / 20.0);
        };
        for l in links().iter().filter(|l| l.up) {
            println!("{l:?}");
        }
        println!("Wi-Fi {:?}, internet {}", system::wifi(), internet());
        println!("so it is {:?}", now());
        time("the adapters", &mut || _ = links());
        time("the way into the internet", &mut || _ = internet());
        time("Wi-Fi", &mut || _ = system::wifi());
    }
}
