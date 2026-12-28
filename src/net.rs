//! Which sites an app may reach. An app lists them in `app.json`, and a
//! helper outside the app's sandbox makes every connection for it.
use serde_json::Value;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// A host name and port.
pub type Site = (String, u16);

/// The sites in a manifest's `network.connect`. Each is `https://` and a
/// host name, with a port if it is not 443. Anything else is left out, so a
/// manifest cannot list an address or a plain `http://` site.
pub fn sites(manifest: &Value) -> Vec<Site> {
    let listed = manifest["network"]["connect"].as_array();
    let origins = listed.into_iter().flatten().filter_map(Value::as_str);
    origins.filter_map(site).collect()
}

fn site(origin: &str) -> Option<Site> {
    let rest = origin.strip_prefix("https://")?;
    let (host, port) = match rest.split_once(':') {
        Some((host, port)) => (host, port.parse().ok()?),
        None => (rest, 443),
    };
    named(host).then(|| (host.to_ascii_lowercase(), port))
}

/// A name the person can read, never a numeric address.
fn named(host: &str) -> bool {
    let label = |label: &str| {
        let plain = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-';
        !label.is_empty() && label.len() <= 63 && label.bytes().all(plain)
    };
    let last = host.rsplit('.').next().unwrap_or_default();
    host.len() <= 253
        && host.contains('.')
        && host.split('.').all(label)
        && last.bytes().all(|byte| byte.is_ascii_alphabetic())
}

/// How a site is written for the person and in a page's policy.
pub fn name((host, port): &Site) -> String {
    match port {
        443 => host.clone(),
        _ => format!("{host}:{port}"),
    }
}

/// "a", "a and b" or "a, b and c".
pub fn names(sites: &[Site]) -> String {
    let names: Vec<String> = sites.iter().map(name).collect();
    match names.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => names.concat(),
    }
}

/// Where a request to the helper wants to go: `CONNECT host:port HTTP/1.1`.
/// The helper only opens tunnels, so nothing else has a target.
pub fn target(head: &str) -> Option<Site> {
    let mut words = head.lines().next()?.split(' ');
    let (method, target) = (words.next()?, words.next()?);
    let (host, port) = target.rsplit_once(':')?;
    (method == "CONNECT").then_some((host.to_ascii_lowercase(), port.parse().ok()?))
}

/// Whether an address is out on the internet. A listed name that leads to
/// this computer or the network around it is not connected to.
pub fn public(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => public4(address),
        IpAddr::V6(address) => match address.to_ipv4_mapped() {
            Some(inner) => public4(inner),
            None => public6(address),
        },
    }
}

fn public4(address: Ipv4Addr) -> bool {
    let shared = address.octets()[0] == 100 && address.octets()[1] & 0xc0 == 64;
    !(address.is_loopback()
        || address.is_private()
        || address.is_link_local()
        || address.is_unspecified()
        || address.is_broadcast()
        || address.is_multicast()
        || shared)
}

fn public6(address: Ipv6Addr) -> bool {
    let first = address.segments()[0];
    let (local, link) = (first & 0xfe00 == 0xfc00, first & 0xffc0 == 0xfe80);
    !(address.is_loopback() || address.is_unspecified() || address.is_multicast() || local || link)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn lists_only_named_https_sites() {
        let manifest = json!({ "network": { "connect": [
            "https://api.open-meteo.com",
            "https://Example.org:8443",
            "http://plain.example.com",
            "https://1.2.3.4",
            "https://localhost",
            "https://[::1]",
            "https://a.example.com/path",
            "https://*.example.com",
            7,
        ] } });
        let expected = [
            ("api.open-meteo.com".to_owned(), 443),
            ("example.org".to_owned(), 8443),
        ];
        assert_eq!(sites(&manifest), expected);
        assert!(sites(&json!({ "network": "https://a.example.com" })).is_empty());
    }

    #[test]
    fn names_sites_for_the_person() {
        let site = |host: &str, port| (host.to_owned(), port);
        assert_eq!(names(&[site("a.org", 443)]), "a.org");
        assert_eq!(
            names(&[site("a.org", 443), site("b.org", 8443)]),
            "a.org and b.org:8443"
        );
        let three = [site("a.org", 443), site("b.org", 443), site("c.org", 443)];
        assert_eq!(names(&three), "a.org, b.org and c.org");
    }

    #[test]
    fn reads_only_tunnel_requests() {
        let site = Some(("api.open-meteo.com".to_owned(), 443));
        assert_eq!(
            target("CONNECT API.open-meteo.com:443 HTTP/1.1\r\n\r\n"),
            site
        );
        assert_eq!(
            target("GET http://api.open-meteo.com/ HTTP/1.1\r\n\r\n"),
            None
        );
        assert_eq!(target("CONNECT api.open-meteo.com HTTP/1.1\r\n\r\n"), None);
        assert_eq!(target(""), None);
    }

    #[test]
    fn keeps_listed_names_off_this_computer_and_its_network() {
        for local in [
            "127.0.0.1",
            "10.1.2.3",
            "192.168.1.1",
            "172.16.0.1",
            "169.254.1.1",
            "100.64.0.1",
            "0.0.0.0",
            "::1",
            "fe80::1",
            "fd00::1",
            "::ffff:127.0.0.1",
            "::ffff:192.168.1.1",
        ] {
            assert!(!public(local.parse().unwrap()), "{local}");
        }
        for out in ["1.1.1.1", "93.184.216.34", "2606:4700::1111"] {
            assert!(public(out.parse().unwrap()), "{out}");
        }
    }
}
