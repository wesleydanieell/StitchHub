use crate::brother::{Brother, Info};
use std::net::Ipv4Addr;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

pub(crate) fn addresses(network: &str) -> Result<Vec<Ipv4Addr>, Box<dyn std::error::Error>> {
    let (ip, prefix) = network
        .split_once('/')
        .ok_or("Use a private IPv4 /24 network")?;
    let ip: Ipv4Addr = ip.parse()?;
    let [a, b, c, d] = ip.octets();
    if prefix != "24" || d != 0 || !ip.is_private() {
        return Err("Use a private IPv4 network address ending in .0/24".into());
    }
    Ok((1..=254).map(|host| Ipv4Addr::new(a, b, c, host)).collect())
}

pub(crate) fn probe(ip: Ipv4Addr) -> Option<Info> {
    // No ICMP dependency: the BP1530L can answer HTTPS even when ping fails.
    Brother::new(ip).ok()?.probe().ok()
}

pub(crate) fn sweep<T: Send>(
    hosts: &[Ipv4Addr],
    check: impl Fn(Ipv4Addr) -> Option<T> + Sync,
) -> Vec<(Ipv4Addr, T)> {
    let next = AtomicUsize::new(0);
    let found = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..24.min(hosts.len()) {
            scope.spawn(|| {
                while let Some(&ip) = hosts.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if let Some(info) = check(ip) {
                        found.lock().unwrap().push((ip, info));
                    }
                }
            });
        }
    });
    let mut found = found.into_inner().unwrap();
    found.sort_by_key(|(ip, _)| *ip);
    found
}

#[cfg(any(unix, test))]
pub(crate) fn neighbours(networks: &[String], json: &str) -> Vec<Ipv4Addr> {
    let Ok(rows) = serde_json::from_str::<Vec<serde_json::Value>>(json) else {
        return vec![];
    };
    let ips = rows
        .iter()
        .filter(|r| r["lladdr"].as_str().is_some())
        .filter(|r| {
            !r["state"].as_array().is_some_and(|states| {
                states
                    .iter()
                    .any(|s| matches!(s.as_str(), Some("FAILED" | "INCOMPLETE")))
            })
        })
        .filter_map(|r| r["dst"].as_str()?.parse::<Ipv4Addr>().ok())
        .collect::<Vec<_>>();
    private_neighbours(networks, ips)
}

fn private_neighbours(
    networks: &[String],
    candidates: impl IntoIterator<Item = Ipv4Addr>,
) -> Vec<Ipv4Addr> {
    let mut ips = candidates
        .into_iter()
        .filter(|ip| {
            ip.is_private()
                && networks.iter().any(|n| {
                    n.strip_suffix("/24")
                        .and_then(|n| n.parse::<Ipv4Addr>().ok())
                        .is_some_and(|n| n.octets()[..3] == ip.octets()[..3])
                })
        })
        .collect::<Vec<_>>();
    ips.sort_unstable();
    ips.dedup();
    ips
}

#[cfg(unix)]
pub(crate) fn nearby_hosts(networks: &[String]) -> Vec<Ipv4Addr> {
    std::process::Command::new("ip")
        .args(["-j", "-4", "neigh", "show"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map_or_else(Vec::new, |o| {
            neighbours(networks, &String::from_utf8_lossy(&o.stdout))
        })
}

#[cfg(windows)]
pub(crate) fn nearby_hosts(networks: &[String]) -> Vec<Ipv4Addr> {
    if networks.is_empty() {
        return Vec::new();
    }
    let output = crate::platform::powershell_command().and_then(|mut command| {
        command.args([
            "-NoProfile", "-NonInteractive", "-Command",
            "Get-NetNeighbor -AddressFamily IPv4 -ErrorAction Stop | Where-Object { $_.State -in 'Reachable','Stale','Delay','Probe' } | Select-Object -ExpandProperty IPAddress",
        ]).output()
    });
    let Ok(output) = output else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&output.stdout);
    private_neighbours(
        networks,
        text.lines().filter_map(|line| line.trim().parse().ok()),
    )
}

pub fn discover(network: &str) -> Result<Vec<(Ipv4Addr, Info)>, Box<dyn std::error::Error>> {
    let hosts = addresses(network)?;
    let nearby = nearby_hosts(&[network.to_owned()]);
    let mut prioritized = hosts;
    prioritized.sort_by_key(|ip| (!nearby.contains(ip), *ip));
    Ok(sweep(&prioritized, probe))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighbours_are_local_unique_and_resolved() {
        let json = r#"[{"dst":"10.42.1.25","lladdr":"a","state":["STALE"]},{"dst":"10.42.1.25","lladdr":"a","state":["REACHABLE"]},{"dst":"10.42.1.26","state":["FAILED"]},{"dst":"10.42.2.25","lladdr":"b"},{"dst":"203.0.113.8","lladdr":"c"}]"#;
        assert_eq!(
            neighbours(&["10.42.1.0/24".into()], json),
            vec![Ipv4Addr::new(10, 42, 1, 25)]
        );
    }

    #[test]
    fn private_subnet_only() {
        let hosts = addresses("10.42.1.0/24").unwrap();
        assert_eq!(hosts.len(), 254);
        assert_eq!(hosts[0], Ipv4Addr::new(10, 42, 1, 1));
        assert_eq!(hosts[253], Ipv4Addr::new(10, 42, 1, 254));
        for bad in [
            "203.0.113.0/24",
            "10.42.1.1/24",
            "10.42.0.0/16",
            "localhost",
            "10.42.1.0/25",
        ] {
            assert!(addresses(bad).is_err());
        }
    }

    #[test]
    fn sweep_filters_and_sorts_results() {
        let hosts = addresses("10.42.1.0/24").unwrap();
        let count = AtomicUsize::new(0);
        let found = sweep(&hosts, |ip| {
            count.fetch_add(1, Ordering::Relaxed);
            let last = ip.octets()[3];
            [24, 5].contains(&last).then_some(last)
        });
        assert_eq!(count.load(Ordering::Relaxed), 254);
        assert_eq!(
            found.iter().map(|(_, value)| *value).collect::<Vec<_>>(),
            [5, 24]
        );
    }
}
