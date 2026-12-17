//! Tailscale 解析、候选二进制选择、接口 CGNAT IP 提取与 WHOIS 单测。

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use super::probe::{parse_cgnat_ips_from_iface_text, parse_status_json};
use super::whois::{is_tailscale_or_loopback_ip, parse_whois_json};

#[test]
fn parses_status_json_with_top_level_version_and_same_user_peers() {
    let raw = serde_json::json!({
        "Version": "1.102.2-t6cac91817",
        "BackendState": "Running",
        "MagicDNSSuffix": "tail64baa.ts.net",
        "Self": {
            "ID": "nbABsoP3Ah11CNTRL",
            "HostName": "mac-dev",
            "DNSName": "mac-dev.tail64baa.ts.net.",
            "UserID": 6878126249428482_i64,
            "TailscaleIPs": ["100.70.210.31"]
        },
        "User": {
            "6878126249428482": {
                "ID": 6878126249428482_i64,
                "LoginName": "user@example.com",
                "DisplayName": "Demo"
            }
        },
        "Peer": {
            "peer-company": {
                "ID": "nmaN3twREX11CNTRL",
                "HostName": "company-mac",
                "DNSName": "company-mac.tail64baa.ts.net.",
                "OS": "macOS",
                "UserID": 6878126249428482_i64,
                "TailscaleIPs": ["100.107.6.115", "fd7a:115c:a1e0::f01:6ce"],
                "Online": true,
                "Active": false
            }
        }
    });
    let st = parse_status_json(raw.to_string().as_bytes(), None).expect("parse status");
    assert!(st.installed);
    assert!(st.running);
    assert_eq!(st.version.as_deref(), Some("1.102.2"));
    assert_eq!(st.peers.len(), 1);
    assert!(st.peers[0].is_same_user);
    assert_eq!(st.peers[0].ipv4, vec!["100.107.6.115"]);
}

#[test]
fn parses_cgnat_ips_from_ifconfig_and_ip_output() {
    let sample = "
utun3: flags=8051<UP,POINTOPOINT,RUNNING,MULTICAST> mtu 1280
\tinet 100.70.210.31 --> 100.70.210.31 netmask 0xffffffff
utun4: flags=8051 mtu 1500
\tinet 192.168.188.5 --> 192.168.188.5 netmask 0xffffff00
";
    assert_eq!(
        parse_cgnat_ips_from_iface_text(sample),
        vec!["100.70.210.31"]
    );
}

#[test]
fn validates_tailscale_ip_ranges_and_whois_json() {
    assert!(is_tailscale_or_loopback_ip(IpAddr::V4(Ipv4Addr::new(
        100, 107, 6, 115
    ))));
    assert!(!is_tailscale_or_loopback_ip(IpAddr::V4(Ipv4Addr::new(
        192, 168, 1, 2
    ))));
    assert!(is_tailscale_or_loopback_ip(IpAddr::V6(Ipv6Addr::new(
        0xfd7a, 0x115c, 0xa1e0, 0, 0, 0, 0xf01, 0x6ce
    ))));

    let whois = serde_json::json!({
        "UserProfile": {
            "ID": 6878126249428482_i64,
            "LoginName": "626928256@qq.com",
            "DisplayName": "Demo"
        },
        "Node": {
            "ID": "nmaN3twREX11CNTRL",
            "ComputedName": "company-mac.tail64baa.ts.net."
        }
    });
    let parsed = parse_whois_json(whois.to_string().as_bytes()).expect("whois");
    assert_eq!(parsed.user_id, 6878126249428482_i64);
    assert_eq!(parsed.node_name, "company-mac.tail64baa.ts.net");
}
