//! What Control Center shows and switches. It has a thread of its own: a display takes a twentieth of a second to change
//! its brightness, and a radio may take whole ones to go off.

use std::ffi::c_void;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use windows::Devices::Radios::{Radio, RadioKind, RadioState};
use windows::Media::Control::*;
use windows::Storage::Streams::{DataReader, IRandomAccessStreamReference};
use windows::Win32::Devices::Display::*;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint};
use windows::Win32::Media::Audio::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::IO::DeviceIoControl;
use windows::core::{GUID, HRESULT, HSTRING, IUnknown, Interface, PCWSTR, PWSTR, w};

use super::apps::taken;
use super::{near, system};
use crate::gfx::bitmap::{Bitmap, clip};
use crate::gfx::canvas::{Canvas, Rect};
use crate::ui::control::{Device, Kind, Media, Output, State};

pub enum Ask {
    /// Control Center is open: keep looking, others may change things too.
    Watch(bool),
    Wifi(bool),
    Bluetooth(bool),
    Focus(bool),
    Dark(bool),
    /// Tell once how things are, and change nothing.
    Look,
    /// From 0 to 1.
    Sound(f32),
    Display(f32),
    /// The id of what is to play from now on.
    Output(String),
    Previous,
    Play,
    Next,
    /// Whether the microphone hears anything.
    Mic(bool),
    /// By a part of the whole, from where it is now: for keys, which know no levels.
    Louder(f32),
    Brighter(f32),
    /// Silence, or an end to it.
    Mute,
    /// The panel with a list that is open: what it lists is looked for.
    Near(Option<Kind>),
    /// A known network by its profile, a paired device by its id.
    Join(String),
    Connect(String),
    /// What was found nearby. That comes from another thread, and not from a click.
    Seen(near::Seen),
}

/// So long the program that plays the music may take for an answer, and a radio to be found or to go on and off.
const SOON: Duration = Duration::from_secs(1);
const LATER: Duration = Duration::from_secs(8);

/// Waits until something has ended, but no longer than that. Returns whether it has.
fn ended(time: Duration, runs: impl Fn() -> bool) -> bool {
    let began = Instant::now();
    while runs() {
        if began.elapsed() > time {
            return false;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    true
}

/// What becomes of something that Windows does meanwhile. Without an end to the waiting a player that hangs would keep this
/// thread for ever, and with it the keys for the volume, which Windows does not get as long as Orchard has them.
macro_rules! within {
    ($time:expr, $what:expr) => {
        $what.and_then(|w| {
            // Zero is that it has only begun. The crate has no name for that.
            if ended($time, || w.Status().is_ok_and(|s| s.0 == 0)) {
                return w.GetResults();
            }
            let _ = w.Cancel();
            Err(windows::core::Error::from_hresult(ERROR_TIMEOUT.to_hresult()))
        })
    };
}

/// Starts the thread. Everything asked has a number; `tell` gets what is there now and the number of the last thing
/// that was done, so that news from before a click can be told from news after it.
pub fn start(tell: impl Fn(u64, State) -> bool + Send + 'static) -> Sender<(u64, Ask)> {
    let (ask, asked) = channel();
    let own = ask.clone();
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        Controls { own: Some(own), ..Controls::default() }.run(asked, tell);
    });
    ask
}

#[derive(Default)]
struct Controls {
    radios: Vec<Radio>,
    media: Option<GlobalSystemMediaTransportControlsSessionManager>,
    /// The cover, and what it belongs to.
    art: Option<(String, Arc<Bitmap>)>,
    dimmer: Option<Dimmer>,
    display: Option<f32>,
    /// For those who look nearby: they answer here.
    own: Option<Sender<(u64, Ask)>>,
    watch: Option<near::Watch>,
    /// What was told last.
    last: State,
}

impl Controls {
    fn run(mut self, asked: Receiver<(u64, Ask)>, tell: impl Fn(u64, State) -> bool) {
        let mut done = 0;
        let mut watching = false;
        self.refresh();
        loop {
            self.last = self.look();
            if !tell(done, self.last.clone()) {
                return;
            }
            let looked = Instant::now();
            // Moving a slider asks for a lot: only when that is over there is time for a look at everything.
            loop {
                let next = if watching {
                    asked.recv_timeout(Duration::from_secs(1).saturating_sub(looked.elapsed()))
                } else {
                    asked.recv().map_err(|_| RecvTimeoutError::Disconnected)
                };
                let all: Vec<(u64, Ask)> = match next {
                    Ok(a) => std::iter::once(a).chain(asked.try_iter()).collect(),
                    Err(RecvTimeoutError::Timeout) => break,
                    Err(RecvTimeoutError::Disconnected) => return,
                };
                // Of all the places a slider went through only the last one counts.
                let sound = all.iter().rposition(|a| matches!(a.1, Ask::Sound(_)));
                let display = all.iter().rposition(|a| matches!(a.1, Ask::Display(_)));
                let mut only_levels = true;
                // What is told at once, without a look at everything else: a sign waits for it.
                let mut quick = false;
                for (i, (number, a)) in all.into_iter().enumerate() {
                    done = done.max(number);
                    only_levels &= matches!(a, Ask::Sound(_) | Ask::Display(_) | Ask::Louder(_) | Ask::Brighter(_) | Ask::Mute | Ask::Seen(_));
                    quick |= matches!(a, Ask::Louder(_) | Ask::Brighter(_) | Ask::Mute | Ask::Seen(_));
                    match a {
                        Ask::Sound(v) if Some(i) == sound => system::set_sound(v),
                        Ask::Display(v) if Some(i) == display => self.set_display(v),
                        Ask::Sound(_) | Ask::Display(_) => {}
                        Ask::Watch(on) => {
                            watching = on;
                            if on {
                                self.refresh();
                            } else {
                                self.near(None);
                            }
                        }
                        Ask::Louder(by) => self.last.sound = system::louder(by),
                        Ask::Mute => self.last.sound = system::mute(),
                        Ask::Brighter(by) => {
                            if let Some(now) = self.display {
                                self.set_display((now + by).clamp(0.0, 1.0));
                            }
                            self.last.display = self.display;
                        }
                        Ask::Near(what) => self.near(what),
                        // An answer that comes after its panel is closed is not wanted any more.
                        Ask::Seen(what) if self.watch.is_some() => match what {
                            near::Seen::Networks(all) => (self.last.hidden, self.last.networks) = (all.is_none(), Some(all.unwrap_or_default())),
                            near::Seen::Gadgets(all) => self.last.gadgets = Some(all),
                        },
                        Ask::Seen(_) => {}
                        Ask::Join(profile) => self.watch.iter().for_each(|w| w.join(profile.clone())),
                        Ask::Connect(id) => self.watch.iter().for_each(|w| w.connect(id.clone())),
                        other => self.act(other),
                    }
                }
                if quick && !tell(done, self.last.clone()) {
                    return;
                }
                if !only_levels || !watching && !quick {
                    break;
                }
            }
        }
    }

    /// Looks for what is only there or not, and for what takes long to ask.
    fn refresh(&mut self) {
        let radios = || -> windows::core::Result<Vec<Radio>> {
            within!(LATER, Radio::RequestAccessAsync())?;
            Ok(within!(LATER, Radio::GetRadiosAsync())?.into_iter().collect())
        };
        self.radios = radios().unwrap_or_default();
        if self.media.is_none() {
            self.media = within!(LATER, GlobalSystemMediaTransportControlsSessionManager::RequestAsync()).ok();
        }
        (self.dimmer, self.display) = Dimmer::find().map_or((None, None), |(d, now)| (Some(d), Some(now)));
    }

    /// Begins to look for what the open panel lists, or ends that.
    fn near(&mut self, what: Option<Kind>) {
        (self.last.networks, self.last.gadgets) = (None, None);
        self.watch = what.zip(self.own.clone()).map(|(kind, own)| near::watch(kind, own));
    }

    fn radio(&self, kind: RadioKind) -> Option<&Radio> {
        self.radios.iter().find(|r| r.Kind() == Ok(kind))
    }

    fn is_on(&self, kind: RadioKind) -> Option<bool> {
        self.radio(kind).map(|r| r.State() == Ok(RadioState::On))
    }

    fn switch(&self, kind: RadioKind, on: bool) {
        if let Some(r) = self.radio(kind) {
            let _ = within!(LATER, r.SetStateAsync(if on { RadioState::On } else { RadioState::Off }));
        }
    }

    fn act(&self, a: Ask) {
        let session = || self.media.as_ref()?.GetCurrentSession().ok();
        match a {
            Ask::Wifi(on) => self.switch(RadioKind::WiFi, on),
            Ask::Bluetooth(on) => self.switch(RadioKind::Bluetooth, on),
            Ask::Focus(on) => set_focus(on),
            Ask::Dark(on) => system::set_dark(on),
            Ask::Output(id) => set_output(&id),
            Ask::Mic(on) => system::set_microphone(on),
            Ask::Previous => drop(session().map(|s| within!(SOON, s.TrySkipPreviousAsync()))),
            Ask::Play => drop(session().map(|s| within!(SOON, s.TryTogglePlayPauseAsync()))),
            Ask::Next => drop(session().map(|s| within!(SOON, s.TrySkipNextAsync()))),
            _ => {}
        }
    }

    fn set_display(&mut self, to: f32) {
        if let Some(d) = &self.dimmer {
            d.set(to);
            self.display = Some(to);
        }
    }

    fn look(&mut self) -> State {
        State {
            net: super::net::now(),
            wifi: self.is_on(RadioKind::WiFi).map(|on| (on, if on { system::network().unwrap_or_default() } else { String::new() })),
            bluetooth: self.is_on(RadioKind::Bluetooth),
            share: system::shares_with(),
            focus: focus(),
            stage: None,
            dark: system::dark(),
            sound: system::sound(),
            display: self.display,
            media: self.playing(),
            outputs: outputs().unwrap_or_default(),
            mic: system::microphone(),
            night: system::night_light(),
            battery: system::battery(),
            saver: system::saves_battery(),
            networks: self.last.networks.take(),
            gadgets: self.last.gadgets.take(),
            hidden: self.last.hidden,
            ..State::default()
        }
    }

    fn playing(&mut self) -> Option<Media> {
        let session = self.media.as_ref()?.GetCurrentSession().ok()?;
        let about = within!(SOON, session.TryGetMediaPropertiesAsync()).ok()?;
        let (title, artist) = (about.Title().ok()?.to_string(), about.Artist().map(|a| a.to_string()).unwrap_or_default());
        if title.is_empty() {
            return None;
        }
        // The cover may come a moment later than the title.
        let key = format!("{title}\n{artist}");
        if self.art.as_ref().is_none_or(|a| a.0 != key) {
            self.art = about.Thumbnail().ok().and_then(|t| cover(&t)).map(|c| (key, Arc::new(c)));
        }
        let playing = session.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()) == Ok(GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing);
        Some(Media { title, artist, playing, art: self.art.as_ref().map(|a| a.1.clone()) })
    }
}

/// The middle of a cover, with round corners.
fn cover(from: &IRandomAccessStreamReference) -> Option<Bitmap> {
    const SIDE: u32 = 160;
    let stream = within!(SOON, from.OpenReadAsync()).ok()?;
    let size = stream.Size().ok().filter(|s| (1..16 << 20).contains(s))? as u32;
    let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0).ok()?).ok()?;
    let mut bytes = vec![0; within!(SOON, reader.LoadAsync(size)).ok()? as usize];
    reader.ReadBytes(&mut bytes).ok()?;
    let picture = image::load_from_memory(&bytes).ok()?.resize_to_fill(SIDE, SIDE, image::imageops::FilterType::CatmullRom).to_rgba8();
    let level = Bitmap::from_rgba(SIDE as usize, SIDE as usize, picture.as_raw());
    let mut c = Canvas { w: SIDE as i32, h: SIDE as i32, px: level.full().px.clone() };
    clip(&mut c, Rect::new(0.0, 0.0, SIDE as f32, SIDE as f32), SIDE as f32 * 0.23);
    Some(Bitmap::from_canvas(c))
}

fn outputs() -> windows::core::Result<Vec<Output>> {
    unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let current = taken(all.GetDefaultAudioEndpoint(eRender, eConsole)?.GetId()?);
        let list = all.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        let mut found = Vec::new();
        for i in 0..list.GetCount()? {
            let device = list.Item(i)?;
            let (Some(id), store) = (taken(device.GetId()?), device.OpenPropertyStore(STGM_READ)?) else { continue };
            let form = store.GetValue(&PKEY_AudioEndpoint_FormFactor).ok().and_then(|v| u32::try_from(&v).ok()).map(|v| EndpointFormFactor(v as i32));
            found.push(Output {
                name: store.GetValue(&PKEY_Device_FriendlyName)?.to_string(),
                current: Some(&id) == current.as_ref(),
                device: if form.is_some_and(|f| f == Headphones || f == Headset) {
                    Device::Headphones
                } else if form == Some(DigitalAudioDisplayDevice) {
                    Device::Screen
                } else {
                    Device::Speakers
                },
                id,
            });
        }
        Ok(found)
    }
}

/// An object of Windows whose interface is not described anywhere, though many programs use it. If Windows changes it
/// one day it gets another id, and this finds nothing.
struct Unlisted(*mut c_void);

impl Unlisted {
    fn new(class: u128, interface: u128) -> Option<Unlisted> {
        unsafe {
            let any: IUnknown = CoCreateInstance(&GUID::from_u128(class), None, CLSCTX_ALL).ok()?;
            let mut found = std::ptr::null_mut();
            any.query(&GUID::from_u128(interface), &mut found).ok().ok()?;
            (!found.is_null()).then_some(Unlisted(found))
        }
    }

    /// The address of the method with a certain number, the three of every object included.
    unsafe fn method(&self, number: usize) -> *const c_void {
        unsafe { *(*(self.0 as *const *const *const c_void)).add(number) }
    }
}

impl Drop for Unlisted {
    fn drop(&mut self) {
        unsafe { std::mem::transmute::<*const c_void, extern "system" fn(*mut c_void) -> u32>(self.method(2))(self.0) };
    }
}

fn set_output(id: &str) {
    // IPolicyConfig: SetDefaultEndpoint(id, role)
    let Some(o) = Unlisted::new(0x870af99c_171d_4f9e_af0d_e63df40c2bc9, 0xf8679f50_850a_41cf_9c72_430f290290c8) else { return };
    let id = HSTRING::from(id);
    unsafe {
        let set: extern "system" fn(*mut c_void, PCWSTR, ERole) -> HRESULT = std::mem::transmute(o.method(13));
        for role in [eConsole, eMultimedia, eCommunications] {
            let _ = set(o.0, PCWSTR(id.as_ptr()), role);
        }
    }
}

const EVERYTHING: &str = "Microsoft.QuietHoursProfile.Unrestricted";
const PRIORITY: PCWSTR = w!("Microsoft.QuietHoursProfile.PriorityOnly");

/// IQuietHoursSettings: get and put UserSelectedProfile.
fn quiet_hours() -> Option<Unlisted> {
    Unlisted::new(0xf53321fa_34f8_4b7f_b9a3_361877cb94cf, 0x6bff4732_81ec_4ffb_ae67_b6c1bc29631f)
}

/// Whether Windows holds notifications back; `None` when it cannot be found out.
fn focus() -> Option<bool> {
    let q = quiet_hours()?;
    let mut profile = PWSTR::null();
    unsafe {
        let get: extern "system" fn(*mut c_void, *mut PWSTR) -> HRESULT = std::mem::transmute(q.method(3));
        get(q.0, &mut profile).ok().ok()?;
    }
    taken(profile).map(|p| p != EVERYTHING)
}

fn set_focus(on: bool) {
    let Some(q) = quiet_hours() else { return };
    let everything = HSTRING::from(EVERYTHING);
    unsafe {
        let put: extern "system" fn(*mut c_void, PCWSTR) -> HRESULT = std::mem::transmute(q.method(4));
        let _ = put(q.0, if on { PRIORITY } else { PCWSTR(everything.as_ptr()) });
    }
}

/// Whatever changes the brightness of the main display.
enum Dimmer {
    /// A display on a cable, spoken to over that cable: the lowest and highest value it takes.
    Cable(u32, u32),
    /// The display of a laptop: the levels it has.
    Built(Vec<u8>),
}

const LCD: PCWSTR = w!("\\\\.\\LCD");
const LEVELS: u32 = 0x23 << 16 | 0x125 << 2;
const GET_LEVEL: u32 = 0x23 << 16 | 0x126 << 2;
const SET_LEVEL: u32 = 0x23 << 16 | 0x127 << 2;

impl Dimmer {
    /// The dimmer and how bright the display is, from 0 to 1.
    fn find() -> Option<(Dimmer, f32)> {
        let (mut low, mut now, mut high) = (0, 0, 0);
        if with_cable(|m| unsafe { GetMonitorBrightness(m, &mut low, &mut now, &mut high) } != 0) == Some(true) && high > low {
            return Some((Dimmer::Cable(low, high), (now.saturating_sub(low)) as f32 / (high - low) as f32));
        }
        let levels = with_lcd(LEVELS, &[], 256).filter(|l| l.len() > 1)?;
        // How bright on mains, how bright on battery, and which of the two is meant.
        let state = with_lcd(GET_LEVEL, &[], 3).filter(|s| s.len() == 3)?;
        let now = if state[0] == 2 { state[2] } else { state[1] };
        let at = levels.iter().position(|l| *l >= now).unwrap_or(levels.len() - 1);
        let part = at as f32 / (levels.len() - 1) as f32;
        Some((Dimmer::Built(levels), part))
    }

    fn set(&self, to: f32) {
        match self {
            Dimmer::Cable(low, high) => {
                let v = low + ((high - low) as f32 * to).round() as u32;
                with_cable(|m| unsafe { SetMonitorBrightness(m, v) });
            }
            Dimmer::Built(levels) => {
                let v = levels[((levels.len() - 1) as f32 * to).round() as usize];
                with_lcd(SET_LEVEL, &[3, v, v], 0);
            }
        }
    }
}

fn with_cable<T>(f: impl FnOnce(HANDLE) -> T) -> Option<T> {
    unsafe {
        let main = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        let mut count = 0;
        GetNumberOfPhysicalMonitorsFromHMONITOR(main, &mut count).ok()?;
        let mut all = vec![PHYSICAL_MONITOR::default(); count as usize];
        GetPhysicalMonitorsFromHMONITOR(main, &mut all).ok()?;
        let answer = all.first().map(|m| f(m.hPhysicalMonitor));
        let _ = DestroyPhysicalMonitors(&all);
        answer
    }
}

/// Sends a request to the display of a laptop; `None` when there is no such display.
fn with_lcd(request: u32, input: &[u8], room: usize) -> Option<Vec<u8>> {
    unsafe {
        let lcd = CreateFileW(LCD, GENERIC_READ.0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None).ok()?;
        let (mut answer, mut got) = (vec![0u8; room], 0);
        let input = (!input.is_empty()).then_some((input.as_ptr().cast(), input.len() as u32));
        let done = DeviceIoControl(lcd, request, input.map(|i| i.0), input.map_or(0, |i| i.1), Some(answer.as_mut_ptr().cast()), room as u32, Some(&mut got), None);
        let _ = CloseHandle(lcd);
        done.ok()?;
        answer.truncate(got as usize);
        Some(answer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(non_snake_case)]
    fn nobody_is_waited_for_for_ever() {
        /// Stands in for what a program does meanwhile.
        struct Work(Instant, Duration);
        struct Status(i32);
        impl Work {
            fn Status(&self) -> windows::core::Result<Status> {
                Ok(Status(i32::from(self.0.elapsed() >= self.1)))
            }
            fn GetResults(&self) -> windows::core::Result<u32> {
                Ok(7)
            }
            fn Cancel(&self) -> windows::core::Result<()> {
                Ok(())
            }
        }
        let (short, began) = (Duration::from_millis(60), Instant::now());
        let work = |takes: u64| windows::core::Result::Ok(Work(Instant::now(), Duration::from_millis(takes)));
        assert_eq!(within!(short, work(20)), Ok(7));
        assert!(within!(short, work(60_000)).is_err() && began.elapsed() < Duration::from_secs(5));
    }

    /// Shows what this computer has; it changes nothing: `cargo test --lib -- --ignored --nocapture controls`
    #[test]
    #[ignore = "depends on the computer"]
    fn what_there_is() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let mut c = Controls::default();
        let t = Instant::now();
        c.refresh();
        println!("refresh {:?}", t.elapsed());
        let t = Instant::now();
        let s = c.look();
        println!("look {:?}", t.elapsed());
        println!("network {:?}", s.net);
        println!("wifi on {:?}, bluetooth {:?}, share {:?}, focus {:?}, dark {}", s.wifi.map(|w| (w.0, !w.1.is_empty())), s.bluetooth, s.share, s.focus, s.dark);
        println!("sound {:?}, display {:?}, media {:?}", s.sound, s.display, s.media.map(|m| (m.playing, m.title.len(), m.art.is_some())));
        println!("microphone {:?}, night light {:?}, battery {:?}, saver {}", s.mic, s.night, s.battery, s.saver);
        s.outputs.iter().for_each(|o| println!("output {} {:?} {}", o.name, o.device, o.current));
    }
}
