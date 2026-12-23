//! Which interface `auto` shows: the one carrying the default route, wired before Wi-Fi
//! (a docked laptop has both), then the lowest route metric; without a default route, an
//! up physical interface. Read again every few seconds, so it follows docking and
//! undocking.

use std::path::Path;

pub const ROUTES: &str = "/proc/net/route";
pub const SYS_NET: &str = "/sys/class/net";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Iface {
    pub name: String,
    /// The lowest metric of its default routes, if it has one.
    pub default_metric: Option<u32>,
    pub wireless: bool,
    pub up: bool,
    /// Backed by a device (not lo, a bridge, a tunnel or a container's veth).
    pub physical: bool,
}

/// Default routes (destination 0.0.0.0, up) as (interface, metric).
pub fn default_routes(text: &str) -> Vec<(String, u32)> {
    text.lines()
        .skip(1)
        .filter_map(|line| {
            let f: Vec<&str> = line.split_whitespace().collect();
            let flags = u32::from_str_radix(f.get(3)?, 16).ok()?;
            let metric = f.get(6)?.parse().ok()?;
            (*f.get(1)? == "00000000" && *f.get(7)? == "00000000" && flags & 1 == 1)
                .then(|| (f[0].to_string(), metric))
        })
        .collect()
}

/// The gateway of `iface`'s default route with the lowest metric (`203.0.113.1`); the
/// table gives addresses as hex in the kernel's (little-endian) byte order.
pub fn gateway(text: &str, iface: &str) -> Option<String> {
    text.lines()
        .skip(1)
        .filter_map(|line| {
            let f: Vec<&str> = line.split_whitespace().collect();
            let flags = u32::from_str_radix(f.get(3)?, 16).ok()?;
            let metric: u32 = f.get(6)?.parse().ok()?;
            let gw = u32::from_str_radix(f.get(2)?, 16).ok()?;
            // Up (1) and through a gateway (2).
            (*f.first()? == iface && *f.get(1)? == "00000000" && flags & 3 == 3 && gw != 0)
                .then_some((metric, gw))
        })
        .min()
        .map(|(_, gw)| std::net::Ipv4Addr::from(gw.to_le_bytes()).to_string())
}

/// The gateway of `iface`, from the routing table now.
pub fn read_gateway(iface: &str) -> Option<String> {
    gateway(&std::fs::read_to_string(ROUTES).ok()?, iface)
}

pub fn pick(ifaces: &[Iface]) -> Option<&str> {
    let routed = ifaces
        .iter()
        .filter(|i| i.up)
        .filter_map(|i| Some((i, i.default_metric?)))
        .min_by_key(|(i, metric)| (i.wireless, *metric));
    if let Some((i, _)) = routed {
        return Some(&i.name);
    }
    ifaces
        .iter()
        .filter(|i| i.up && i.physical)
        .min_by_key(|i| (i.wireless, i.name.clone()))
        .map(|i| i.name.as_str())
}

/// The interfaces in `names` as the system sees them now.
pub fn describe(names: &[String], routes_text: &str, sys: &Path) -> Vec<Iface> {
    let routes = default_routes(routes_text);
    names
        .iter()
        .filter(|n| *n != "lo")
        .map(|name| {
            let dir = sys.join(name);
            let read = |f: &str| std::fs::read_to_string(dir.join(f)).unwrap_or_default();
            let state = read("operstate");
            let up = match state.trim() {
                "up" => true,
                "unknown" => read("carrier").trim() == "1",
                _ => false,
            };
            Iface {
                name: name.clone(),
                default_metric: routes.iter().filter(|(n, _)| n == name).map(|r| r.1).min(),
                wireless: dir.join("wireless").exists() || dir.join("phy80211").exists(),
                up,
                physical: dir.join("device").exists(),
            }
        })
        .collect()
}

/// `auto`'s pick among the interfaces in `/proc/net/dev` right now.
pub fn auto(names: &[String]) -> Option<String> {
    let routes = std::fs::read_to_string(ROUTES).unwrap_or_default();
    let ifaces = describe(names, &routes, Path::new(SYS_NET));
    pick(&ifaces).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROUTE_TABLE: &str =
        "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT
enp5s0\t00000000\t017100CB\t0003\t0\t0\t100\t00000000\t0\t0\t0
wlan0\t00000000\t017100CB\t0003\t0\t0\t600\t00000000\t0\t0\t0
enp5s0\t007100CB\t00000000\t0001\t0\t0\t100\t00FFFFFF\t0\t0\t0
wlan0\t007100CB\t00000000\t0001\t0\t0\t600\t00FFFFFF\t0\t0\t0
";

    #[test]
    fn gateways() {
        assert_eq!(
            gateway(ROUTE_TABLE, "wlan0").as_deref(),
            Some("203.0.113.1")
        );
        assert_eq!(gateway(ROUTE_TABLE, "eth9"), None);
        let on_link = "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask
wg0\t00000000\t00000000\t0001\t0\t0\t0\t00000000
";
        assert_eq!(gateway(on_link, "wg0"), None, "no gateway on the route");
    }

    fn iface(name: &str, metric: Option<u32>, wireless: bool, up: bool) -> Iface {
        Iface {
            name: name.into(),
            default_metric: metric,
            wireless,
            up,
            physical: true,
        }
    }

    #[test]
    fn default_routes_only() {
        assert_eq!(
            default_routes(ROUTE_TABLE),
            [("enp5s0".to_string(), 100), ("wlan0".to_string(), 600)]
        );
        assert!(default_routes("").is_empty());
    }

    #[test]
    fn docked_prefers_the_wire() {
        let both = [
            iface("wlan0", Some(600), true, true),
            iface("eth0", Some(100), false, true),
        ];
        assert_eq!(pick(&both), Some("eth0"));
        // Even if the Wi-Fi's route were preferred, a wire that's up and routed wins.
        let both = [
            iface("wlan0", Some(50), true, true),
            iface("eth0", Some(100), false, true),
        ];
        assert_eq!(pick(&both), Some("eth0"));
    }

    #[test]
    fn undocked_follows_the_route() {
        let ifaces = [
            iface("wlan0", Some(600), true, true),
            iface("eth0", Some(100), false, false),
        ];
        assert_eq!(pick(&ifaces), Some("wlan0"), "the wire is down");
        let ifaces = [
            iface("eth0", None, false, true),
            iface("wlan0", Some(600), true, true),
        ];
        assert_eq!(
            pick(&ifaces),
            Some("wlan0"),
            "the wire has no default route"
        );
    }

    #[test]
    fn no_route_falls_back_to_an_up_device() {
        let mut virt = iface("virbr0", None, false, true);
        virt.physical = false;
        let ifaces = [
            virt.clone(),
            iface("wlan0", None, true, true),
            iface("eth0", None, false, false),
        ];
        assert_eq!(pick(&ifaces), Some("wlan0"));
        assert_eq!(pick(&[virt]), None);
        assert_eq!(pick(&[]), None);
    }

    #[test]
    fn this_machine_describes() {
        let names: Vec<String> = crate::net::dev::read()
            .into_iter()
            .map(|(n, _)| n)
            .collect();
        let ifaces = describe(
            &names,
            &std::fs::read_to_string(ROUTES).unwrap_or_default(),
            Path::new(SYS_NET),
        );
        assert!(ifaces.iter().all(|i| i.name != "lo"));
    }
}
