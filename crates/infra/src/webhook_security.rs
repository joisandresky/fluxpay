use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use anyhow::{Context, ensure};
use url::Url;

pub fn validate_webhook_ip(ip: IpAddr, allow_private: bool) -> anyhow::Result<()> {
    ensure!(
        !ip.is_unspecified() && !ip.is_multicast(),
        "webhook target address is not routable"
    );
    match ip {
        IpAddr::V4(v4) => {
            ensure!(!v4.is_broadcast(), "webhook target address is broadcast");
            ensure!(
                !is_link_local_v4(v4),
                "webhook target address is link-local/metadata"
            );
            if !allow_private && is_private_v4(v4) {
                anyhow::bail!("webhook target address is private/loopback and disabled by policy");
            }
        }
        IpAddr::V6(v6) => {
            ensure!(
                !is_link_local_v6(v6),
                "webhook target address is link-local/metadata"
            );
            if !allow_private && is_private_v6(v6) {
                anyhow::bail!("webhook target address is private/loopback and disabled by policy");
            }
        }
    }
    Ok(())
}

fn is_link_local_v4(ip: Ipv4Addr) -> bool {
    let octets = ip.octets();
    octets[0] == 169 && octets[1] == 254
}

fn is_private_v4(ip: Ipv4Addr) -> bool {
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || (ip.octets()[0] == 100 && (ip.octets()[1] & 0b1100_0000) == 64)
}

fn is_link_local_v6(ip: Ipv6Addr) -> bool {
    (ip.segments()[0] & 0xffc0) == 0xfe80
}

fn is_private_v6(ip: Ipv6Addr) -> bool {
    ip.is_loopback() || ip.is_unique_local() || is_link_local_v6(ip) || ip.is_unicast_link_local()
}

/// Resolve the webhook host once, enforce the IP policy on every resolved address,
/// and return an optional domain to pin plus the chosen socket address.
pub async fn resolve_webhook_target(
    raw_url: &str,
    allow_private: bool,
) -> anyhow::Result<(Option<String>, SocketAddr)> {
    let url = Url::parse(raw_url).context("invalid webhook URL")?;
    ensure!(
        matches!(url.scheme(), "http" | "https")
            && url.host().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && url.fragment().is_none(),
        "webhook URL must be an HTTP(S) URL without credentials or fragment"
    );
    let host = url.host_str().context("webhook URL missing host")?;
    let port = url
        .port_or_known_default()
        .context("webhook URL missing port")?;
    let addresses: Vec<SocketAddr> = tokio::net::lookup_host((host, port))
        .await
        .with_context(|| format!("could not resolve webhook host {host}"))?
        .collect();
    ensure!(
        !addresses.is_empty(),
        "webhook host resolved to no addresses"
    );
    for address in &addresses {
        validate_webhook_ip(address.ip(), allow_private)?;
    }
    let pinned = addresses[0];
    let domain = host.parse::<IpAddr>().is_err().then(|| host.to_owned());
    Ok((domain, pinned))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_metadata_and_link_local_even_when_private_allowed() {
        assert!(validate_webhook_ip("169.254.169.254".parse().unwrap(), true).is_err());
        assert!(validate_webhook_ip("fe80::1".parse().unwrap(), true).is_err());
        assert!(validate_webhook_ip("0.0.0.0".parse().unwrap(), true).is_err());
        assert!(validate_webhook_ip("224.0.0.1".parse().unwrap(), true).is_err());
    }

    #[test]
    fn private_address_policy_is_configurable() {
        let loopback: IpAddr = "127.0.0.1".parse().unwrap();
        assert!(validate_webhook_ip(loopback, true).is_ok());
        assert!(validate_webhook_ip(loopback, false).is_err());
        let private: IpAddr = "10.0.0.5".parse().unwrap();
        assert!(validate_webhook_ip(private, true).is_ok());
        assert!(validate_webhook_ip(private, false).is_err());
        let public: IpAddr = "203.0.113.10".parse().unwrap();
        assert!(validate_webhook_ip(public, false).is_ok());
    }
}
