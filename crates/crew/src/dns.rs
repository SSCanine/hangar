//! Name lookups that work on networks where apps can't send plain DNS (UDP port 53).
//!
//! iroh normally asks DNS servers itself. Some PCs block that: a VPN, a strict
//! firewall, a captive network. Addresses are then looked up through the operating system, the
//! same way a browser does, and the TXT records iroh uses to find a peer by key go over
//! DNS-over-HTTPS (port 443). iroh's own resolver is still tried first for TXT.

use iroh::dns::{BoxIter, DnsError, DnsResolver, Resolver, TxtRecordData};
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::pin::Pin;
use std::time::Duration;

type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send + 'static>>;

const DOH: [&str; 2] = ["https://1.1.1.1/dns-query", "https://dns.google/resolve"];

#[derive(Debug, Clone)]
pub struct CrewResolver {
    inner: DnsResolver,
    http: reqwest::Client,
}

pub fn resolver() -> DnsResolver {
    DnsResolver::custom(CrewResolver::new())
}

impl CrewResolver {
    fn new() -> Self {
        CrewResolver {
            inner: DnsResolver::new(),
            http: reqwest::Client::builder().timeout(Duration::from_secs(8)).build().unwrap_or_default(),
        }
    }
}

fn err(msg: impl Into<String>) -> DnsError {
    DnsError::from(n0_error::AnyError::from_string(msg.into()))
}

async fn os_lookup(host: String) -> Result<Vec<IpAddr>, DnsError> {
    let h = host.trim_end_matches('.').to_string();
    let addrs = tokio::time::timeout(Duration::from_secs(8), tokio::net::lookup_host((h.as_str(), 0)))
        .await
        .map_err(|_| err(format!("looking up {h} timed out")))?
        .map_err(|e| err(format!("looking up {h}: {e}")))?;
    Ok(addrs.map(|a| a.ip()).collect())
}

/// Splits DoH JSON TXT data (`"part one" "part two"`, with `\"` escapes) into its strings.
pub(crate) fn txt_strings(data: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let (mut inq, mut esc, mut quoted) = (false, false, false);
    for c in data.chars() {
        if inq {
            if esc {
                cur.push(c);
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == '"' {
                inq = false;
                out.push(std::mem::take(&mut cur));
            } else {
                cur.push(c);
            }
        } else if c == '"' {
            inq = true;
            quoted = true;
        }
    }
    if !quoted && !data.is_empty() {
        out.push(data.to_string());
    }
    out
}

impl CrewResolver {
    async fn doh_txt(http: reqwest::Client, host: String) -> Result<Vec<TxtRecordData>, DnsError> {
        let name = host.trim_end_matches('.').to_string();
        let mut last = err("no DNS-over-HTTPS server answered");
        for url in DOH {
            let res = http.get(url).query(&[("name", name.as_str()), ("type", "TXT")]).header("accept", "application/dns-json").send().await;
            let v: serde_json::Value = match res {
                Ok(r) => match r.json().await {
                    Ok(v) => v,
                    Err(e) => {
                        last = err(e.to_string());
                        continue;
                    }
                },
                Err(e) => {
                    last = err(e.to_string());
                    continue;
                }
            };
            let recs: Vec<TxtRecordData> = v["Answer"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter(|r| r["type"].as_u64() == Some(16))
                        .filter_map(|r| r["data"].as_str())
                        .map(|d| TxtRecordData::from(txt_strings(d)))
                        .collect()
                })
                .unwrap_or_default();
            return Ok(recs);
        }
        Err(last)
    }
}

impl Resolver for CrewResolver {
    fn lookup_ipv4(&self, host: String) -> BoxFuture<Result<BoxIter<Ipv4Addr>, DnsError>> {
        let inner = self.inner.clone();
        Box::pin(async move {
            let v4 = |v: Vec<IpAddr>| -> Vec<Ipv4Addr> { v.into_iter().filter_map(|a| if let IpAddr::V4(a) = a { Some(a) } else { None }).collect() };
            let found = match os_lookup(host.clone()).await.map(v4) {
                Ok(v) if !v.is_empty() => v,
                _ => v4(inner.lookup_ipv4(host, Duration::from_secs(5)).await?.collect()),
            };
            Ok(Box::new(found.into_iter()) as BoxIter<Ipv4Addr>)
        })
    }

    fn lookup_ipv6(&self, host: String) -> BoxFuture<Result<BoxIter<Ipv6Addr>, DnsError>> {
        Box::pin(async move {
            let v = os_lookup(host).await?;
            let v6: Vec<Ipv6Addr> = v.into_iter().filter_map(|a| if let IpAddr::V6(a) = a { Some(a) } else { None }).collect();
            Ok(Box::new(v6.into_iter()) as BoxIter<Ipv6Addr>)
        })
    }

    fn lookup_txt(&self, host: String) -> BoxFuture<Result<BoxIter<TxtRecordData>, DnsError>> {
        let inner = self.inner.clone();
        let http = self.http.clone();
        Box::pin(async move {
            if let Ok(Ok(it)) = tokio::time::timeout(Duration::from_secs(3), inner.lookup_txt(host.clone(), Duration::from_secs(3))).await {
                let v: Vec<TxtRecordData> = it.collect();
                return Ok(Box::new(v.into_iter()) as BoxIter<TxtRecordData>);
            }
            let v = CrewResolver::doh_txt(http, host).await?;
            Ok(Box::new(v.into_iter()) as BoxIter<TxtRecordData>)
        })
    }

    fn clear_cache(&self) {
        self.inner.clear_cache();
    }

    fn reset(&self) -> Box<dyn Resolver> {
        Box::new(CrewResolver::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn txt_parts_are_split_and_unescaped() {
        assert_eq!(txt_strings(r#""a=1" "b \"x\"""#), vec!["a=1".to_string(), "b \"x\"".to_string()]);
        assert_eq!(txt_strings("plain"), vec!["plain".to_string()]);
    }
}
