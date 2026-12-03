use crate::brother::{Brother, Info};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

fn addresses(network: &str) -> Result<Vec<Ipv4Addr>, Box<dyn std::error::Error>> {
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

fn probe(ip: Ipv4Addr) -> Option<Info> {
    // No ICMP dependency: the BP1530L can answer HTTPS even when ping fails.
    let socket = SocketAddr::from((ip, 443));
    TcpStream::connect_timeout(&socket, Duration::from_millis(1200)).ok()?;
    Brother::new(ip).ok()?.probe().ok()
}

fn sweep<T: Send>(
    hosts: &[Ipv4Addr],
    check: impl Fn(Ipv4Addr) -> Option<T> + Sync,
) -> Vec<(Ipv4Addr, T)> {
    let next = AtomicUsize::new(0);
    let found = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..16.min(hosts.len()) {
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

pub fn discover(network: &str) -> Result<Vec<(Ipv4Addr, Info)>, Box<dyn std::error::Error>> {
    Ok(sweep(&addresses(network)?, probe))
}

#[cfg(test)]
mod tests {
    use super::*;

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
