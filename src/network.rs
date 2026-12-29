//! What a dungeon may reach on the network: the saved rules, and the routes they
//! come down to. Podman gives the guest only these routes, and the guest has no
//! right to add others. `engine.rs` makes the network.

use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::net::Ipv4Addr;

/// Podman's address for this computer, `host.containers.internal` in the guest.
const HOST: Range = Range::new([169, 254, 1, 2], 32);
/// Private, carrier (also Tailscale) and link-local addresses. The last include
/// a cloud provider's metadata service.
const LOCAL: [Range; 5] = [
    Range::new([10, 0, 0, 0], 8),
    Range::new([100, 64, 0, 0], 10),
    Range::new([169, 254, 0, 0], 16),
    Range::new([172, 16, 0, 0], 12),
    Range::new([192, 168, 0, 0], 16),
];
/// "This network", loopback, multicast and reserved addresses are never routed.
const UNUSED: [Range; 3] = [
    Range::new([0, 0, 0, 0], 8),
    Range::new([127, 0, 0, 0], 8),
    Range::new([224, 0, 0, 0], 3),
];
const ALL: Range = Range::new([0, 0, 0, 0], 0);
/// Each entry can add a few dozen routes, which are command-line arguments.
pub(crate) const MAX_ENTRIES: usize = 100;

/// An IPv4 address or CIDR range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub(crate) struct Range {
    first: u32,
    bits: u8,
}

impl Range {
    const fn new(address: [u8; 4], bits: u8) -> Self {
        Self {
            first: u32::from_be_bytes(address),
            bits,
        }
    }

    fn mask(bits: u8) -> u32 {
        u32::MAX.checked_shl(32 - u32::from(bits)).unwrap_or(0)
    }

    /// With the length even for one address, as Podman wants it.
    pub(crate) fn cidr(self) -> String {
        format!("{}/{}", Ipv4Addr::from(self.first), self.bits)
    }

    fn span(self) -> Span {
        (self.first, self.first | !Self::mask(self.bits))
    }
}

impl std::fmt::Display for Range {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", Ipv4Addr::from(self.first))?;
        if self.bits < 32 {
            write!(f, "/{}", self.bits)?;
        }
        Ok(())
    }
}

impl From<Range> for String {
    fn from(range: Range) -> Self {
        range.to_string()
    }
}

impl TryFrom<String> for Range {
    type Error = Error;
    fn try_from(text: String) -> Result<Self> {
        text.parse()
    }
}

impl std::str::FromStr for Range {
    type Err = Error;
    fn from_str(text: &str) -> Result<Self> {
        let (address, bits) = text.split_once('/').unwrap_or((text, "32"));
        if address.parse::<std::net::Ipv6Addr>().is_ok() {
            return Err(Error::new(
                "only IPv4 addresses work here. A dungeon with network limits has no IPv6",
            ));
        }
        match (address.parse::<Ipv4Addr>(), bits.parse::<u8>()) {
            (Ok(address), Ok(bits)) if bits <= 32 => Ok(Self {
                first: u32::from(address) & Self::mask(bits),
                bits,
            }),
            _ => Err(Error::new(
                "use an address such as 192.168.1.50 or a range such as 10.0.0.0/8. Names such as example.com do not work, because their addresses change",
            )),
        }
    }
}

/// The saved rules. The default is no limit at all, and no network of its own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(crate) struct Network {
    /// Services on this computer that listen on more than its loopback address.
    pub(crate) localhost: bool,
    pub(crate) local_network: bool,
    pub(crate) internet: bool,
    /// Reachable even where the three settings say no.
    pub(crate) allow: Vec<Range>,
    /// Never reachable; wins over everything else.
    pub(crate) block: Vec<Range>,
}

impl Default for Network {
    fn default() -> Self {
        Self {
            localhost: true,
            local_network: true,
            internet: true,
            allow: vec![],
            block: vec![],
        }
    }
}

impl Network {
    /// Nothing is off limits, so the engine's own network does.
    pub(crate) fn is_open(&self) -> bool {
        self.localhost && self.local_network && self.internet && self.block.is_empty()
    }

    /// Nothing that could serve a download is reachable.
    pub(crate) fn is_closed(&self) -> bool {
        !self.localhost && !self.local_network && !self.internet && self.allow.is_empty()
    }

    /// The routes that make these rules true. `own` are this computer's addresses:
    /// it answers on each of them, not only on `HOST`.
    pub(crate) fn routes(&self, own: &[Ipv4Addr]) -> BTreeSet<Range> {
        let spans = |ranges: &[Range]| ranges.iter().map(|r| r.span()).collect::<Vec<_>>();
        let own: Vec<Range> = own
            .iter()
            .map(|a| Range::new(a.octets(), 32))
            .chain([HOST])
            .collect();
        let mut open = Vec::new();
        if self.internet {
            open.extend(subtract(vec![ALL.span()], &spans(&LOCAL)));
        }
        if self.local_network {
            open.extend(spans(&LOCAL));
        }
        open.extend(spans(&self.allow));
        if self.localhost {
            open.push(HOST.span());
        } else {
            // A range that happens to contain this computer does not mean it; its
            // exact address does.
            let hidden: Vec<Range> = own
                .into_iter()
                .filter(|address| !self.allow.contains(address))
                .collect();
            open = subtract(open, &spans(&hidden));
        }
        open = subtract(open, &spans(&self.block));
        open = subtract(open, &spans(&UNUSED));
        merge(open).into_iter().flat_map(ranges).collect()
    }

    /// For people, after "it can reach".
    pub(crate) fn describe(&self) -> String {
        let places = [
            (self.internet, "the internet"),
            (self.local_network, "your local network"),
            (self.localhost, "this computer"),
        ];
        let named = |on: bool, last: &str| {
            let names: Vec<&str> = places.iter().filter(|p| p.0 == on).map(|p| p.1).collect();
            match names.as_slice() {
                [] => String::new(),
                [one] => one.to_string(),
                [rest @ .., end] => format!("{} {last} {end}", rest.join(", ")),
            }
        };
        let list = |ranges: &[Range]| {
            let text: Vec<String> = ranges.iter().map(Range::to_string).collect();
            text.join(", ")
        };
        let mut text = match (named(true, "and"), named(false, "or")) {
            (open, _) if open.is_empty() => "nothing".into(),
            (open, closed) if closed.is_empty() => open,
            (open, closed) => format!("{open}, but not {closed}"),
        };
        if !self.allow.is_empty() {
            text = format!("{text}; always {}", list(&self.allow));
        }
        if !self.block.is_empty() {
            text = format!("{text}; never {}", list(&self.block));
        }
        text
    }
}

/// First and last address.
type Span = (u32, u32);

fn subtract(mut from: Vec<Span>, cuts: &[Span]) -> Vec<Span> {
    for &(start, end) in cuts {
        from = from
            .into_iter()
            .flat_map(|(first, last)| {
                if end < first || last < start {
                    return vec![(first, last)];
                }
                let mut left = Vec::new();
                if first < start {
                    left.push((first, start - 1));
                }
                if end < last {
                    left.push((end + 1, last));
                }
                left
            })
            .collect();
    }
    from
}

fn merge(mut spans: Vec<Span>) -> Vec<Span> {
    spans.sort_unstable();
    let mut merged: Vec<Span> = Vec::new();
    for (first, last) in spans {
        match merged.last_mut() {
            Some(before) if first <= before.1.saturating_add(1) => before.1 = before.1.max(last),
            _ => merged.push((first, last)),
        }
    }
    merged
}

/// The fewest CIDR ranges that cover exactly this span.
fn ranges((first, last): Span) -> Vec<Range> {
    let (mut next, end) = (u64::from(first), u64::from(last) + 1);
    let mut found = Vec::new();
    while next < end {
        let aligned = if next == 0 { 32 } else { next.trailing_zeros() };
        let host_bits = aligned.min((end - next).ilog2()).min(32);
        found.push(Range {
            first: next as u32,
            bits: (32 - host_bits) as u8,
        });
        next += 1 << host_bits;
    }
    found
}

/// This computer's own IPv4 addresses, without loopback, from `/proc/net/fib_trie`.
pub(crate) fn own_addresses(table: &str) -> Vec<Ipv4Addr> {
    let mut found = BTreeSet::new();
    let mut address = None;
    for line in table.lines().map(str::trim) {
        if let Some(text) = line.strip_prefix("|-- ") {
            address = text.parse::<Ipv4Addr>().ok();
        } else if line == "/32 host LOCAL" {
            found.extend(address.filter(|a| !a.is_loopback()));
        }
    }
    found.into_iter().collect()
}

/// The routes through a gateway in the text of `/proc/net/route`. `None` if it is
/// not such a table.
pub(crate) fn routes_in(table: &str) -> Option<BTreeSet<Range>> {
    let mut lines = table.lines();
    lines.next().filter(|head| head.starts_with("Iface"))?;
    let mut found = BTreeSet::new();
    for line in lines {
        let fields: Vec<&str> = line.split_whitespace().collect();
        // Addresses are printed as numbers in this computer's byte order.
        let field = |i: usize| {
            let number = u32::from_str_radix(fields.get(i)?, 16).ok()?;
            Some(u32::from_be_bytes(number.to_ne_bytes()))
        };
        let (first, gateway, mask) = (field(1)?, field(2)?, field(7)?);
        if gateway != 0 {
            found.insert(Range {
                first,
                bits: mask.count_ones() as u8,
            });
        }
    }
    Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(text: &str) -> Range {
        text.parse().unwrap()
    }

    fn reaches(rules: &Network, own: &[Ipv4Addr], address: &str) -> bool {
        let address = u32::from(address.parse::<Ipv4Addr>().unwrap());
        rules
            .routes(own)
            .iter()
            .any(|r| r.span().0 <= address && address <= r.span().1)
    }

    fn closed() -> Network {
        Network {
            localhost: false,
            local_network: false,
            internet: false,
            ..Network::default()
        }
    }

    #[test]
    fn each_setting_opens_only_its_own_addresses() {
        let own = [
            "192.168.0.5".parse().unwrap(),
            "203.0.113.7".parse().unwrap(),
        ];
        let places = [
            ("169.254.1.2", "localhost"),
            ("192.168.0.1", "local"),
            ("10.255.255.255", "local"),
            ("100.100.100.100", "local"),
            ("169.254.169.254", "local"),
            ("172.31.0.1", "local"),
            ("1.1.1.1", "internet"),
            ("172.32.0.1", "internet"),
            ("223.255.255.255", "internet"),
            // This computer's other addresses are not a way around `localhost`.
            ("192.168.0.5", ""),
            ("203.0.113.7", ""),
            ("127.0.0.1", ""),
            ("0.0.0.0", ""),
            ("224.0.0.1", ""),
            ("255.255.255.255", ""),
        ];
        for on in ["", "localhost", "local", "internet"] {
            let rules = Network {
                localhost: on == "localhost",
                local_network: on == "local",
                internet: on == "internet",
                ..Network::default()
            };
            for (address, place) in places {
                let expected = !on.is_empty() && place == on;
                assert_eq!(reaches(&rules, &own, address), expected, "{on}: {address}");
            }
        }
        assert!(closed().routes(&own).is_empty());
    }

    #[test]
    fn block_wins_over_allow_which_wins_over_the_settings() {
        let own = ["192.168.0.5".parse().unwrap()];
        let mut rules = Network {
            allow: vec![range("192.168.0.0/24")],
            block: vec![range("192.168.0.9"), range("1.0.0.0/8")],
            internet: true,
            ..closed()
        };
        assert!(reaches(&rules, &own, "192.168.0.8"));
        assert!(!reaches(&rules, &own, "192.168.0.9"));
        assert!(!reaches(&rules, &own, "192.168.1.8"));
        assert!(!reaches(&rules, &own, "1.1.1.1"));
        assert!(reaches(&rules, &own, "2.0.0.0"));
        // Only its exact address means this computer.
        assert!(!reaches(&rules, &own, "192.168.0.5"));
        rules.allow.push(range("192.168.0.5"));
        assert!(reaches(&rules, &own, "192.168.0.5"));
        rules.block.push(range("0.0.0.0/0"));
        assert!(rules.routes(&own).is_empty());
    }

    #[test]
    fn spans_become_exact_ranges() {
        let text = |span| {
            ranges(span)
                .iter()
                .map(Range::to_string)
                .collect::<Vec<_>>()
        };
        assert_eq!(text((0, u32::MAX)), ["0.0.0.0/0"]);
        assert_eq!(text((u32::MAX, u32::MAX)), ["255.255.255.255"]);
        assert_eq!(text((1, 4)), ["0.0.0.1", "0.0.0.2/31", "0.0.0.4"]);
        assert_eq!(
            merge(vec![(5, 9), (0, 4), (20, 30), (25, 26)]),
            [(0, 9), (20, 30)]
        );
    }

    #[test]
    fn entries_are_ipv4_addresses_or_ranges() {
        assert_eq!(range("192.168.1.77/24").to_string(), "192.168.1.0/24");
        assert_eq!(range("1.2.3.4/32").to_string(), "1.2.3.4");
        for bad in [
            "example.com",
            "1.2.3",
            "1.2.3.4/33",
            "1.2.3.4/",
            "",
            "1.2.3.4,x",
        ] {
            assert!(bad.parse::<Range>().is_err(), "{bad}");
        }
        let v6 = "fe80::/10".parse::<Range>().unwrap_err().to_string();
        assert!(v6.contains("IPv6"), "{v6}");
        let rules: Network = serde_json::from_str(r#"{"internet":false}"#).unwrap();
        assert!(rules.localhost && rules.local_network && !rules.internet);
        assert!(serde_json::from_str::<Network>(r#"{"proxy":true}"#).is_err());
    }

    #[test]
    fn kernel_tables_are_read() {
        let trie = "Main:\n     |-- 192.168.0.0\n        /24 link UNICAST\nLocal:\n\
            \x20       |-- 127.0.0.1\n           /32 host LOCAL\n\
            \x20    |-- 192.168.0.5\n        /32 host LOCAL\n\
            \x20    |-- 192.168.0.255\n        /32 link BROADCAST\n";
        assert_eq!(
            own_addresses(trie),
            ["192.168.0.5".parse::<Ipv4Addr>().unwrap()]
        );
        let hex = |a: [u8; 4]| format!("{:08X}", u32::from_ne_bytes(a));
        let table = format!(
            "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\n\
             eth0\t{}\t{}\t0003\t0\t0\t100\t{}\n\
             eth0\t{}\t00000000\t0001\t0\t0\t0\t{}\n",
            hex([8, 0, 0, 0]),
            hex([10, 89, 0, 1]),
            hex([254, 0, 0, 0]),
            hex([10, 89, 0, 0]),
            hex([255, 255, 255, 0]),
        );
        assert_eq!(
            routes_in(&table),
            Some(BTreeSet::from([range("8.0.0.0/7")]))
        );
        assert_eq!(routes_in(""), None);
    }

    #[test]
    fn rules_read_as_a_sentence() {
        assert_eq!(closed().describe(), "nothing");
        let rules = Network {
            localhost: false,
            local_network: false,
            allow: vec![range("192.168.1.50")],
            block: vec![range("1.0.0.0/8")],
            ..Network::default()
        };
        assert_eq!(
            rules.describe(),
            "the internet, but not your local network or this computer; always 192.168.1.50; never 1.0.0.0/8"
        );
    }
}
