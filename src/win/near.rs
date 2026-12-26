//! What is nearby: the wireless networks and the devices that are paired over Bluetooth, for the panels of Control Center.
//! Both take Windows a while, so they are looked for on a thread of their own, and only while their panel is open.
//!
//! A network is joined and a device connected without asking for anything: Windows has the password of a network it knows.
//! For one that it does not know, Windows itself asks.

use std::ffi::c_void;
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use windows::Devices::Enumeration::{DeviceInformation, DeviceInformationKind};
use windows::Media::Control::GlobalSystemMediaTransportControlsSessionMediaProperties as Song;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_ContainerId;
use windows::Win32::Foundation::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::KernelStreaming::*;
use windows::Win32::NetworkManagement::WiFi::*;
use windows::Win32::System::Com::*;
use windows::core::{GUID, HSTRING, Interface, PCWSTR};

use super::apps::taken;
use super::controls::Ask;
use crate::ui::control::{Gadget, Kind, Link, Network, Sort};

/// What was found.
pub enum Seen {
    /// `None` when Windows does not tell: since version 24H2 it only does while programs may know where the computer is.
    Networks(Option<Vec<Network>>),
    Gadgets(Vec<Gadget>),
}

enum Todo {
    Join(String),
    Connect(String),
}

/// As long as this is there somebody looks.
pub struct Watch(Sender<Todo>);

impl Watch {
    /// By the name of its profile.
    pub fn join(&self, profile: String) {
        let _ = self.0.send(Todo::Join(profile));
    }

    pub fn connect(&self, id: String) {
        let _ = self.0.send(Todo::Connect(id));
    }
}

/// From one look to the next. A device takes longer to answer than a network.
const TURN: Duration = Duration::from_millis(1500);
/// After this time what still has not worked did not.
const PATIENCE: Duration = Duration::from_secs(15);

pub fn watch(kind: Kind, tell: Sender<(u64, Ask)>) -> Watch {
    let (send, asked) = channel();
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if kind == Kind::Wifi {
            scan();
        }
        // What is being connected, and since when.
        let mut pending: Option<(String, Instant)> = None;
        loop {
            let waits = |id: &str| pending.as_ref().is_some_and(|p| p.0 == id && p.1.elapsed() < PATIENCE);
            let joining = |id: &str, link: Link| if link == Link::Off && waits(id) { Link::Joining } else { link };
            let seen = if kind == Kind::Wifi {
                let mut all = networks().ok();
                all.iter_mut().flatten().for_each(|n| n.link = joining(n.profile.as_deref().unwrap_or("\0"), n.link));
                Seen::Networks(all)
            } else {
                let mut all = gadgets().unwrap_or_default();
                all.iter_mut().for_each(|g| g.link = joining(&g.id, g.link));
                Seen::Gadgets(all)
            };
            if tell.send((0, Ask::Seen(seen))).is_err() {
                return;
            }
            match asked.recv_timeout(TURN) {
                Ok(Todo::Join(profile)) => {
                    join(&profile);
                    pending = Some((profile, Instant::now()));
                }
                Ok(Todo::Connect(id)) => {
                    connect(&id);
                    pending = Some((id, Instant::now()));
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    });
    Watch(send)
}

// ---- networks

/// The way to the service for wireless networks, closed when it goes.
struct Air(HANDLE);

impl Air {
    fn open() -> Option<Air> {
        let (mut version, mut client) = (0, HANDLE::default());
        (unsafe { WlanOpenHandle(2, None, &mut version, &mut client) } == 0).then_some(Air(client))
    }

    fn adapters(&self) -> Vec<GUID> {
        unsafe {
            let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
            if WlanEnumInterfaces(self.0, None, &mut list) != 0 || list.is_null() {
                return Vec::new();
            }
            let all = std::slice::from_raw_parts((*list).InterfaceInfo.as_ptr(), (*list).dwNumberOfItems as usize).iter().map(|i| i.InterfaceGuid).collect();
            WlanFreeMemory(list as *const _);
            all
        }
    }
}

impl Drop for Air {
    fn drop(&mut self) {
        unsafe { WlanCloseHandle(self.0, None) };
    }
}

/// Has the adapters listen for new networks. That takes them some seconds, and nobody waits for it.
fn scan() {
    if let Some(air) = Air::open() {
        for a in air.adapters() {
            unsafe { WlanScan(air.0, &a, None, None, None) };
        }
    }
}

fn networks() -> Result<Vec<Network>, u32> {
    let Some(air) = Air::open() else { return Ok(Vec::new()) };
    let mut found = Vec::new();
    for adapter in air.adapters() {
        unsafe {
            let mut list: *mut WLAN_AVAILABLE_NETWORK_LIST = std::ptr::null_mut();
            let answer = WlanGetAvailableNetworkList(air.0, &adapter, 0, None, &mut list);
            if answer == ERROR_ACCESS_DENIED.0 {
                return Err(answer);
            }
            if answer != 0 || list.is_null() {
                continue;
            }
            let all = std::slice::from_raw_parts((*list).Network.as_ptr(), (*list).dwNumberOfItems as usize);
            found.extend(all.iter().filter_map(described));
            WlanFreeMemory(list as *const _);
        }
    }
    Ok(sorted(found))
}

fn described(n: &WLAN_AVAILABLE_NETWORK) -> Option<Network> {
    let ssid = &n.dot11Ssid;
    let name = String::from_utf8_lossy(&ssid.ucSSID[..(ssid.uSSIDLength as usize).min(ssid.ucSSID.len())]).into_owned();
    let profile = String::from_utf16_lossy(&n.strProfileName[..n.strProfileName.iter().position(|c| *c == 0).unwrap_or(0)]);
    let q = n.wlanSignalQuality;
    // One without a name is hidden: whoever wants that one knows it, and does so in the settings.
    (!name.trim_matches('\0').is_empty()).then(|| Network {
        name,
        profile: (!profile.is_empty()).then_some(profile),
        signal: if q > 60 { 2 } else if q > 30 { 1 } else { 0 },
        locked: n.bSecurityEnabled.as_bool(),
        link: if n.dwFlags & WLAN_AVAILABLE_NETWORK_CONNECTED != 0 { Link::On } else { Link::Off },
    })
}

/// Every network once, first the one that is connected, then those that are known, then the strongest.
fn sorted(mut all: Vec<Network>) -> Vec<Network> {
    all.sort_by_key(|n| (n.link != Link::On, n.profile.is_none(), u8::MAX - n.signal, n.name.to_lowercase()));
    let mut once: Vec<Network> = Vec::new();
    for n in all {
        if !once.iter().any(|o| o.name == n.name) {
            once.push(n);
        }
    }
    once
}

/// Joins a network that Windows knows already.
fn join(profile: &str) {
    let Some(air) = Air::open() else { return };
    let name = HSTRING::from(profile);
    let how = WLAN_CONNECTION_PARAMETERS {
        wlanConnectionMode: wlan_connection_mode_profile,
        strProfile: PCWSTR(name.as_ptr()),
        pDot11Ssid: std::ptr::null_mut(),
        pDesiredBssidList: std::ptr::null_mut(),
        dot11BssType: dot11_BSS_type_any,
        dwFlags: 0,
    };
    // The first adapter that takes it.
    air.adapters().iter().any(|a| unsafe { WlanConnect(air.0, a, &how, None) } == 0);
}

// ---- devices

/// The two kinds of Bluetooth. Without the last words Windows would first listen for half a minute what else is around.
const CLASSIC: &str = "{e0cbf06c-cd8b-4647-bb8a-263b43f0f974}";
const FRUGAL: &str = "{bb7bb05e-5972-42b5-94fc-76eaa7084d49}";
const PAIRED: &str = "System.Devices.Aep.IsPaired";

fn query(protocol: &str) -> HSTRING {
    let known = "System.Devices.Aep.IsPaired:=System.StructuredQueryType.Boolean#True OR System.Devices.Aep.Bluetooth.IssueInquiry:=System.StructuredQueryType.Boolean#False";
    format!("System.Devices.DevObjectType:=5 AND System.Devices.Aep.ProtocolId:=\"{protocol}\" AND ({known})").into()
}

const CONNECTED: &str = "System.Devices.Aep.IsConnected";
const CONTAINER: &str = "System.Devices.Aep.ContainerId";
const CATEGORY: &str = "System.Devices.Aep.Category";

/// The id of a device is the one of the box that it is: what plays sound and what is paired have that in common.
fn gadgets() -> windows::core::Result<Vec<Gadget>> {
    let speakers = speakers().unwrap_or_default();
    let mut found: Vec<Gadget> = Vec::new();
    for protocol in [CLASSIC, FRUGAL] {
        let wanted = like(Song::Genres, [PAIRED, CONNECTED, CONTAINER, CATEGORY].map(HSTRING::from).into());
        for d in DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(&query(protocol), &wanted, DeviceInformationKind::AssociationEndpoint)?.join()? {
            let (name, about) = (d.Name()?.to_string(), d.Properties()?);
            let value = |key: &str| about.Lookup(&key.into()).ok()?.cast::<windows::Foundation::IPropertyValue>().ok();
            let is = |key: &str| value(key).is_some_and(|v| v.GetBoolean() == Ok(true));
            if !is(PAIRED) {
                continue;
            }
            let on = is(CONNECTED);
            let Some(id) = value(CONTAINER).and_then(|v| v.GetGuid().ok()) else { continue };
            let mut categories = windows::core::Array::new();
            if let Some(v) = value(CATEGORY) {
                let _ = v.GetStringArray(&mut categories);
            }
            let (id, sort) = (format!("{id:?}"), sort_of(&categories.iter().map(HSTRING::to_string).collect::<Vec<_>>()));
            let (ours, playing) = speakers.iter().find(|s| s.0 == id).map_or((false, false), |s| (true, s.1));
            // Some devices are paired in both ways.
            match found.iter_mut().find(|g| g.id == id) {
                Some(g) if on => g.link = Link::On,
                Some(_) => {}
                None if name.is_empty() => {}
                None => found.push(Gadget { name, link: if on || playing { Link::On } else { Link::Off }, sort: if ours && sort == Sort::Other { Sort::Headphones } else { sort }, ours, id }),
            }
        }
    }
    found.sort_by_key(|g| (g.link != Link::On, !g.ours, g.name.to_lowercase()));
    Ok(found)
}

/// A list of the kind that some function returns. The crate for Windows has no name for the lists of WinRT, but whatever
/// takes one takes this.
fn like<A, T: From<Vec<HSTRING>>>(_: fn(&A) -> windows::core::Result<T>, all: Vec<HSTRING>) -> T {
    all.into()
}

/// Windows calls them by words like "Audio.Headphone" or "Input.Mouse".
fn sort_of(categories: &[String]) -> Sort {
    let names = [("headphone", Sort::Headphones), ("headset", Sort::Headphones), ("speaker", Sort::Speaker), ("audio", Sort::Speaker), ("mouse", Sort::Mouse), ("keyboard", Sort::Keyboard), ("phone", Sort::Phone), ("gam", Sort::Gamepad)];
    let all = categories.join(" ").to_lowercase();
    names.into_iter().find(|n| all.contains(n.0)).map_or(Sort::Other, |n| n.1)
}

/// What plays or could play sound: the box it is in, and whether it is there.
fn speakers() -> windows::core::Result<Vec<(String, bool)>> {
    let mut all: Vec<(String, bool)> = Vec::new();
    for (device, there) in endpoints()? {
        // Only Bluetooth can be told to connect.
        let Some(id) = box_of(&device).filter(|_| part_of(&device).is_ok_and(|p| p.to_lowercase().contains("bth"))) else { continue };
        match all.iter_mut().find(|a| a.0 == id) {
            Some(a) => a.1 |= there,
            None => all.push((id, there)),
        }
    }
    Ok(all)
}

fn endpoints() -> windows::core::Result<Vec<(IMMDevice, bool)>> {
    unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let list = all.EnumAudioEndpoints(eRender, DEVICE_STATE(DEVICE_STATE_ACTIVE.0 | DEVICE_STATE_UNPLUGGED.0))?;
        (0..list.GetCount()?).map(|i| list.Item(i)).map(|d| d.and_then(|d| Ok((d.clone(), d.GetState()? == DEVICE_STATE_ACTIVE)))).collect()
    }
}

fn box_of(device: &IMMDevice) -> Option<String> {
    unsafe {
        let v = device.OpenPropertyStore(STGM_READ).ok()?.GetValue(&PKEY_Device_ContainerId).ok()?;
        let inner = &v.Anonymous.Anonymous;
        let id = inner.Anonymous.puuid;
        (inner.vt == windows::Win32::System::Variant::VT_CLSID && !id.is_null()).then(|| format!("{:?}", *id))
    }
}

/// The name of the part of the computer that a loudspeaker hangs on.
fn part_of(device: &IMMDevice) -> windows::core::Result<String> {
    unsafe {
        let plan: IDeviceTopology = device.Activate(CLSCTX_ALL, None)?;
        let far = plan.GetConnector(0)?.GetDeviceIdConnectedTo()?;
        Ok(taken(far).unwrap_or_default())
    }
}

/// Asks headphones to connect, in the way that the settings of Windows do it: with a property that the driver for sound
/// over Bluetooth describes. They may be off or far away: then nothing comes of it.
fn connect(id: &str) {
    let ask = |device: &IMMDevice| -> windows::core::Result<()> {
        unsafe {
            let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let driver: IKsControl = all.GetDevice(&HSTRING::from(part_of(device)?))?.Activate(CLSCTX_ALL, None)?;
            let mut what = KSIDENTIFIER::default();
            what.Anonymous.Anonymous = KSIDENTIFIER_0_0 { Set: KSPROPSETID_BtAudio, Id: KSPROPERTY_ONESHOT_RECONNECT.0 as u32, Flags: KSPROPERTY_TYPE_GET };
            let mut got = 0;
            driver.KsProperty(&what, size_of::<KSIDENTIFIER>() as u32, std::ptr::null_mut::<c_void>(), 0, &mut got)
        }
    };
    for (device, _) in endpoints().unwrap_or_default().iter().filter(|(d, there)| !there && box_of(d).as_deref() == Some(id)) {
        let _ = ask(device);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_networks_come_first_and_each_only_once() {
        let net = |name: &str, known: bool, signal, link| Network { name: name.into(), profile: known.then(|| name.into()), signal, locked: true, link };
        let all = vec![net("Кафе", false, 2, Link::Off), net("Дача", true, 0, Link::Off), net("Дом", true, 1, Link::On), net("Дом", false, 2, Link::Off), net("Аэропорт", false, 2, Link::Off), net("Работа", true, 2, Link::Off)];
        let names: Vec<String> = sorted(all).into_iter().map(|n| n.name).collect();
        assert_eq!(names, ["Дом", "Работа", "Дача", "Аэропорт", "Кафе"]);
    }

    #[test]
    fn a_network_is_described_and_one_without_a_name_is_not() {
        let mut n = WLAN_AVAILABLE_NETWORK { wlanSignalQuality: 45, bSecurityEnabled: true.into(), dwFlags: WLAN_AVAILABLE_NETWORK_CONNECTED | WLAN_AVAILABLE_NETWORK_HAS_PROFILE, ..Default::default() };
        assert!(described(&n).is_none());
        let name = "Дом".as_bytes();
        n.dot11Ssid.ucSSID[..name.len()].copy_from_slice(name);
        n.dot11Ssid.uSSIDLength = name.len() as u32;
        assert_eq!(described(&n), Some(Network { name: "Дом".into(), profile: None, signal: 1, locked: true, link: Link::On }));
        n.strProfileName[..2].copy_from_slice(&[b'a' as u16, b'b' as u16]);
        assert_eq!(described(&n).unwrap().profile.as_deref(), Some("ab"));
    }

    #[test]
    fn devices_are_told_apart_by_the_words_of_windows() {
        let sort = |words: &[&str]| sort_of(&words.iter().map(|w| w.to_string()).collect::<Vec<_>>());
        assert_eq!(sort(&["Audio", "Audio.Headphone"]), Sort::Headphones);
        assert_eq!(sort(&["Input.Mouse", "Input"]), Sort::Mouse);
        assert_eq!(sort(&["Communication.Phone.Smart"]), Sort::Phone);
        assert_eq!((sort(&["Audio.Speaker"]), sort(&["Input.Gaming"]), sort(&[])), (Sort::Speaker, Sort::Gamepad, Sort::Other));
    }

    /// Only asks and changes nothing: `cargo test --profile quick --lib -- --ignored --nocapture what_is_nearby`
    #[test]
    #[ignore = "depends on the computer"]
    fn what_is_nearby() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let t = Instant::now();
        match networks() {
            Ok(all) => println!("{} networks in {:?}, known {}, connected {}", all.len(), t.elapsed(), all.iter().filter(|n| n.profile.is_some()).count(), all.iter().filter(|n| n.link == Link::On).count()),
            Err(e) => println!("networks are not told: {e} in {:?}", t.elapsed()),
        }
        let t = Instant::now();
        let all = gadgets();
        println!("devices in {:?}: {:?}", t.elapsed(), all.map(|a| a.iter().map(|g| (g.sort, g.link, g.ours)).collect::<Vec<_>>()));
        println!("sound over Bluetooth: {:?}", speakers().map(|s| s.len()));
    }
}
