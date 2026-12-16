//! IPv4 networks as Python's `ipaddress.IPv4Network` reads them (what `scripts/config-change.sh` asks for `smbAllow`): four decimal octets
//! without leading zeros, an optional `/` with a prefix length, a netmask or a hostmask, and, when strict, no host bits.

/// A network: its first address and its prefix length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Network {
    first: u32,
    prefix: u32,
}

/// Why a text is no network.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NotANetwork {
    /// The address or the mask is not written as Python reads it.
    Spelling,
    /// Strict, and the address has bits set after the prefix.
    HostBits,
}

fn all_ascii_digits(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|letter| letter.is_ascii_digit())
}

/// `_ip_int_from_string`: four octets of 1 to 3 digits, none with a leading zero, none over 255.
fn address(text: &str) -> Option<u32> {
    let mut octets = text.split('.');
    let mut value: u32 = 0;
    for _ in 0..4 {
        let octet = octets.next()?;
        if !all_ascii_digits(octet) || octet.len() > 3 || (octet != "0" && octet.starts_with('0')) {
            return None;
        }
        let number: u32 = octet.parse().ok().filter(|number| *number <= 255)?;
        value = (value << 8) | number;
    }
    octets.next().is_none().then_some(value)
}

/// `_prefix_from_ip_int`: the length of a netmask (ones, then zeros); None for any other number.
fn mask_prefix(mask: u32) -> Option<u32> {
    let prefix = 32 - mask.trailing_zeros().min(32);
    let ones = if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - prefix)
    };
    (mask == ones).then_some(prefix)
}

/// `_make_netmask`: a prefix length, else a netmask, else a hostmask.
fn prefix_of(text: &str) -> Option<u32> {
    if all_ascii_digits(text) {
        return text.parse::<u32>().ok().filter(|prefix| *prefix <= 32);
    }
    let mask = address(text)?;
    mask_prefix(mask).or_else(|| mask_prefix(!mask))
}

fn netmask(prefix: u32) -> u32 {
    if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - prefix)
    }
}

impl Network {
    /// `IPv4Network(text, strict)`.
    pub(super) fn parse(text: &str, is_strict: bool) -> Result<Network, NotANetwork> {
        let mut parts = text.split('/');
        let (Some(first), mask, None) = (parts.next(), parts.next(), parts.next()) else {
            return Err(NotANetwork::Spelling);
        };
        let ip = address(first).ok_or(NotANetwork::Spelling)?;
        let prefix = match mask {
            None => 32,
            Some(mask) => prefix_of(mask).ok_or(NotANetwork::Spelling)?,
        };
        let network = ip & netmask(prefix);
        if is_strict && network != ip {
            return Err(NotANetwork::HostBits);
        }
        Ok(Network {
            first: network,
            prefix,
        })
    }

    fn last(self) -> u32 {
        self.first | !netmask(self.prefix)
    }

    /// `str(network)`: `a.b.c.d/n`.
    pub(super) fn cidr(self) -> String {
        format!("{}/{}", std::net::Ipv4Addr::from(self.first), self.prefix)
    }

    /// The first address and the prefix length.
    #[cfg(test)]
    pub(super) fn as_pair(self) -> (u32, u32) {
        (self.first, self.prefix)
    }

    /// `subnet_of`: every address of `self` is an address of `other`.
    pub(super) fn is_inside(self, other: Network) -> bool {
        other.first <= self.first && other.last() >= self.last()
    }
}
