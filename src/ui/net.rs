//! How the computer is connected: what the menu bar and Control Center say about it, worked out from what Windows tells
//! of its adapters.

/// What carries the connection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Via {
    Cable,
    /// The strength of the signal, from 0 to 2.
    Wifi(u8),
    /// There is Wi-Fi, but it is connected to nothing.
    Idle,
    /// No cable is plugged in and there is no Wi-Fi.
    #[default]
    Nothing,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Net {
    pub via: Via,
    /// Whether the connection leads into the internet, as far as Windows knows.
    pub internet: bool,
}

/// One adapter as Windows describes it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Link {
    pub wifi: bool,
    /// A device one could touch, and not a VPN, a virtual switch or a filter in front of another adapter.
    pub real: bool,
    /// Plugged in and running.
    pub up: bool,
    /// There is a way out of the local network behind it.
    pub gateway: bool,
    /// It has no address at all, not even one that it has given to itself: a virtual switch has taken it over and uses it.
    pub bare: bool,
    /// The way with the lowest number is the one Windows takes.
    pub metric: u32,
}

/// `wifi` asks the wireless part of Windows, which takes it longer than all the rest: `None` is no adapter, `Some(None)`
/// one that is not connected. With a cable nobody has to know.
pub fn choose(links: &[Link], wifi: impl FnOnce() -> Option<Option<u8>>, internet: bool) -> Net {
    let real = || links.iter().filter(|l| l.real && l.up);
    let way = |wifi: bool| real().filter(|l| l.wifi == wifi && l.gateway).map(|l| l.metric).min();
    let cable = real().any(|l| !l.wifi);
    // A cable that leads nowhere, to a printer or a camera, does not hide the Wi-Fi that everything goes through.
    let first = match (way(false), way(true)) {
        (Some(c), Some(w)) => c <= w,
        (None, Some(_)) => real().any(|l| !l.wifi && l.bare),
        _ => cable,
    };
    let via = if first {
        Via::Cable
    } else {
        match wifi() {
            Some(Some(level)) => Via::Wifi(level),
            _ if cable => Via::Cable,
            Some(None) => Via::Idle,
            None => Via::Nothing,
        }
    };
    Net { via, internet: internet && matches!(via, Via::Cable | Via::Wifi(_)) }
}

/// So many seconds a new connection has to find its way into the internet before anything is said about that.
const GRACE: f32 = 5.0;

/// Keeps a connection that has only just come up from being called a broken one.
#[derive(Debug, Default)]
pub struct Patience {
    last: Option<Via>,
    /// Seconds since the connection came up; nothing for the one that was there from the start.
    young: Option<f32>,
}

impl Patience {
    /// `dt` is how long ago this was asked last.
    pub fn judge(&mut self, now: Net, dt: f32) -> Net {
        // Another strength of the signal is no other connection.
        let same = self.last.is_none_or(|l| std::mem::discriminant(&l) == std::mem::discriminant(&now.via));
        self.last = Some(now.via);
        self.young = if same { self.young.map(|t| t + dt).filter(|t| *t < GRACE && !now.internet) } else { Some(0.0) };
        Net { internet: now.internet || self.young.is_some() && matches!(now.via, Via::Cable | Via::Wifi(_)), ..now }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CABLE: Link = Link { wifi: false, real: true, up: true, gateway: true, bare: false, metric: 25 };
    const WIFI: Link = Link { wifi: true, metric: 50, ..CABLE };
    /// A tunnel that takes everything: Windows prefers it to all others.
    const TUNNEL: Link = Link { real: false, metric: 0, ..CABLE };

    fn via(links: &[Link], wifi: Option<Option<u8>>) -> Via {
        choose(links, || wifi, true).via
    }

    #[test]
    fn a_cable_is_a_cable_whatever_lies_over_it() {
        let off = Some(None);
        assert_eq!(via(&[CABLE], off), Via::Cable);
        assert_eq!(via(&[TUNNEL, CABLE, Link { gateway: false, ..TUNNEL }], off), Via::Cable, "a VPN does not hide it");
        let out = Link { up: false, gateway: false, ..CABLE };
        assert_eq!(via(&[TUNNEL, out], off), Via::Idle, "and does not pass for one");
        assert_eq!(via(&[TUNNEL, out], None), Via::Nothing);
        assert_eq!(via(&[TUNNEL, out, WIFI], Some(Some(1))), Via::Wifi(1));
        assert_eq!(via(&[], None), Via::Nothing);
    }

    #[test]
    fn of_two_connections_the_one_in_use_is_shown() {
        let on = Some(Some(2));
        assert_eq!(via(&[WIFI, CABLE], on), Via::Cable);
        assert_eq!(via(&[Link { metric: 10, ..WIFI }, CABLE], on), Via::Wifi(2), "the user prefers it");
        let printer = Link { gateway: false, ..CABLE };
        assert_eq!(via(&[printer, WIFI], on), Via::Wifi(2));
        assert_eq!(via(&[printer], Some(None)), Via::Cable, "better than nothing");
        // A virtual switch sits on the cable and has its address.
        assert_eq!(via(&[Link { bare: true, ..printer }, WIFI, TUNNEL], on), Via::Cable);
    }

    #[test]
    fn the_internet_is_only_there_with_a_connection() {
        assert!(choose(&[CABLE], || None, true).internet && !choose(&[CABLE], || None, false).internet);
        // What a tunnel remembers after the cable was pulled out.
        assert!(!choose(&[TUNNEL], || Some(None), true).internet);
    }

    #[test]
    fn a_new_connection_gets_a_moment() {
        let net = |via, internet| Net { via, internet };
        let mut p = Patience::default();
        assert!(!p.judge(net(Via::Cable, false), 0.0).internet, "this one has had its time before Orchard started");
        let mut p = Patience::default();
        p.judge(net(Via::Idle, false), 0.0);
        assert_eq!(p.judge(net(Via::Cable, false), 2.0), net(Via::Cable, true));
        assert!(p.judge(net(Via::Cable, false), 2.0).internet && p.judge(net(Via::Cable, false), 2.0).internet);
        assert_eq!(p.judge(net(Via::Cable, false), 2.0), net(Via::Cable, false), "now it is known");
        assert_eq!(p.judge(net(Via::Idle, false), 2.0), net(Via::Idle, false));
        // Once it has worked, the loss is told at once, also when only the signal has changed.
        p.judge(net(Via::Wifi(2), false), 2.0);
        p.judge(net(Via::Wifi(2), true), 1.0);
        assert!(!p.judge(net(Via::Wifi(1), false), 1.0).internet);
    }
}
