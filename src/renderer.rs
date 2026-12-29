//! DLNA 音響：搜尋、讀取描述檔、SOAP 控制。
use crate::error::{Result, err};
use std::{
    collections::BTreeSet,
    net::{IpAddr, Ipv4Addr, UdpSocket},
    thread,
    time::{Duration, Instant},
};

const AVT: &str = "urn:schemas-upnp-org:service:AVTransport:1";
const RC: &str = "urn:schemas-upnp-org:service:RenderingControl:1";
const CM: &str = "urn:schemas-upnp-org:service:ConnectionManager:1";

/// 不回應自動搜尋的音響，用這些常見位置直接找。
const GUESSES: &[&str] = &[
    ":8080/description.xml",
    ":1400/xml/device_description.xml",
    ":49152/description.xml",
    ":49153/description.xml",
    ":49154/description.xml",
    ":80/description.xml",
    ":8080/DeviceDescription.xml",
    ":8080/MediaRenderer/desc.xml",
    ":55000/nrc/ddd.xml",
];

#[derive(Debug, Clone)]
pub struct Renderer {
    pub id: String,
    pub name: String,
    pub model: String,
    pub location: String,
    avt: String,
    rc: Option<String>,
    cm: Option<String>,
}

#[derive(Debug, Default)]
pub struct Position {
    pub time: Option<u32>,
    pub text: Option<String>,
    pub uri: String,
}

fn agent(timeout: Duration) -> ureq::Agent {
    // 區域網路內的裝置，不能經過系統代理。
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .http_status_as_error(false)
        .proxy(None)
        .build()
        .into()
}

pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn join(base: &str, p: &str) -> String {
    if p.starts_with("http://") || p.starts_with("https://") {
        return p.into();
    }
    let host_end = base
        .find("://")
        .and_then(|i| base[i + 3..].find('/').map(|j| i + 3 + j))
        .unwrap_or(base.len());
    if p.starts_with('/') {
        format!("{}{p}", &base[..host_end])
    } else {
        let dir = base[host_end..]
            .rfind('/')
            .map_or(host_end, |i| host_end + i);
        format!("{}/{p}", &base[..dir])
    }
}

fn parse(xml: &str, location: &str) -> Option<Renderer> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let text = |n: roxmltree::Node, tag: &str| {
        n.children()
            .find(|c| c.tag_name().name() == tag)
            .and_then(|c| c.text())
            .map(|t| t.trim().to_string())
    };
    let base = text(doc.root_element(), "URLBase")
        .filter(|b| !b.is_empty())
        .unwrap_or(location.into());
    let dev = doc.descendants().find(|n| {
        n.tag_name().name() == "device"
            && text(*n, "deviceType").is_some_and(|t| t.contains(":MediaRenderer:"))
    })?;
    let svc = |kind: &str| {
        dev.descendants()
            .find(|n| {
                n.tag_name().name() == "service"
                    && text(*n, "serviceType").is_some_and(|t| t == kind)
            })
            .and_then(|n| text(n, "controlURL"))
            .map(|u| join(&base, &u))
    };
    Some(Renderer {
        id: text(dev, "UDN")?.trim_start_matches("uuid:").into(),
        name: text(dev, "friendlyName").unwrap_or_default(),
        model: text(dev, "modelName").unwrap_or_default(),
        location: location.into(),
        avt: svc(AVT)?,
        rc: svc(RC),
        cm: svc(CM),
    })
}

fn load_with(location: &str, timeout: Duration) -> Option<Renderer> {
    let mut r = agent(timeout).get(location).call().ok()?;
    if r.status() != 200 {
        return None;
    }
    parse(&r.body_mut().read_to_string().ok()?, location)
}

/// 接受描述檔網址、IP 或 IP:連接埠。
pub fn open(addr: &str) -> Result<Renderer> {
    let fix = t!(
        "Make sure the speaker is on and on the same network as this computer, then run `encorecast doctor`"
    );
    if addr.starts_with("http://") {
        return load_with(addr, Duration::from_secs(5)).ok_or_else(|| {
            err(
                "device_unreachable",
                t!(
                    "{addr} did not respond or is not a DLNA speaker",
                    addr = addr
                ),
                fix,
            )
        });
    }
    let host = addr.split(':').next().unwrap_or_default();
    if host.parse::<Ipv4Addr>().is_err() {
        return Err(err(
            "usage",
            t!("Not a valid address: {addr}", addr = addr),
            t!("Enter an IP such as 192.0.2.10, or a description URL"),
        ));
    }
    let urls: Vec<String> = if addr.contains(':') {
        let paths: BTreeSet<_> = GUESSES
            .iter()
            .map(|g| &g[g.find('/').expect("都有路徑")..])
            .collect();
        paths.iter().map(|p| format!("http://{addr}{p}")).collect()
    } else {
        GUESSES
            .iter()
            .map(|g| format!("http://{addr}{g}"))
            .collect()
    };
    let jobs: Vec<_> = urls
        .into_iter()
        .map(|u| thread::spawn(move || load_with(&u, Duration::from_secs(4))))
        .collect();
    let found: Vec<_> = jobs
        .into_iter()
        .filter_map(|j| j.join().ok().flatten())
        .collect();
    found.into_iter().next().ok_or_else(|| {
        err(
            "device_unreachable",
            t!("No DLNA speaker was found at {addr}", addr = addr),
            fix,
        )
    })
}

pub fn discover(wait: Duration) -> Vec<Renderer> {
    let ips: Vec<Ipv4Addr> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|i| match i.ip() {
            IpAddr::V4(v) if !v.is_loopback() => Some(v),
            _ => None,
        })
        .collect();
    let jobs: Vec<_> = ips
        .into_iter()
        .map(|ip| thread::spawn(move || search(ip, wait)))
        .collect();
    let urls: BTreeSet<String> = jobs
        .into_iter()
        .filter_map(|j| j.join().ok())
        .flatten()
        .collect();
    let jobs: Vec<_> = urls
        .into_iter()
        .map(|u| thread::spawn(move || load_with(&u, Duration::from_secs(3))))
        .collect();
    let mut out: Vec<Renderer> = jobs
        .into_iter()
        .filter_map(|j| j.join().ok().flatten())
        .collect();
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out.dedup_by(|a, b| a.id == b.id);
    out
}

fn search(ip: Ipv4Addr, wait: Duration) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let Ok(s) = UdpSocket::bind((ip, 0)) else {
        return out;
    };
    let _ = s.set_read_timeout(Some(Duration::from_millis(200)));
    let msg = "M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\n\
               ST: urn:schemas-upnp-org:device:MediaRenderer:1\r\n\r\n";
    for _ in 0..2 {
        let _ = s.send_to(msg.as_bytes(), "239.255.255.250:1900");
    }
    let end = Instant::now() + wait;
    let mut buf = [0u8; 4096];
    while Instant::now() < end {
        if let Ok((n, _)) = s.recv_from(&mut buf) {
            for line in String::from_utf8_lossy(&buf[..n]).lines() {
                if let Some((k, v)) = line.split_once(':')
                    && k.trim().eq_ignore_ascii_case("location")
                {
                    out.insert(v.trim().to_string());
                }
            }
        }
    }
    out
}

pub fn seconds(t: &str) -> Option<u32> {
    let mut it = t
        .split('.')
        .next()?
        .split(':')
        .map(|p| p.parse::<u32>().ok());
    let (h, m, s) = (it.next()??, it.next()??, it.next()??);
    Some(h * 3600 + m * 60 + s)
}

pub fn host(location: &str) -> &str {
    let h = location.split("://").nth(1).unwrap_or_default();
    h.split(['/', ':']).next().unwrap_or_default()
}

/// 電腦連到這台音響時使用的 IP，不寫死，換網路也不用改設定。
pub fn local_ip(host: &str) -> Result<IpAddr> {
    let s = UdpSocket::bind("0.0.0.0:0")?;
    s.connect((host, 9))
        .and_then(|()| s.local_addr())
        .map(|a| a.ip())
        .map_err(|e| {
            err(
                "device_unreachable",
                t!("There is no network route to the speaker: {why}", why = e),
                t!("Check this computer's network connection"),
            )
        })
}

impl Renderer {
    pub fn host(&self) -> &str {
        host(&self.location)
    }
    pub fn local_ip(&self) -> Result<IpAddr> {
        local_ip(self.host())
    }

    fn soap(
        &self,
        url: Option<&String>,
        svc: &str,
        action: &str,
        args: &[(&str, &str)],
    ) -> Result<Vec<(String, String)>> {
        let url = url.ok_or_else(|| {
            err(
                "device_rejected",
                t!(
                    "The speaker does not offer the service {action} needs",
                    action = action
                ),
                t!("This speaker does not support it"),
            )
        })?;
        let args: String = args
            .iter()
            .map(|(k, v)| format!("<{k}>{}</{k}>", escape(v)))
            .collect();
        let body = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" \
             s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><u:{action} xmlns:u=\"{svc}\">{args}</u:{action}></s:Body></s:Envelope>"
        );
        let unreachable = |e: String| {
            err(
                "device_unreachable",
                t!("{action} got no response: {why}", action = action, why = e),
                t!("Make sure the speaker is on and connected to the network"),
            )
        };
        let mut r = agent(Duration::from_secs(6))
            .post(url)
            .header("Content-Type", "text/xml; charset=\"utf-8\"")
            .header("SOAPACTION", format!("\"{svc}#{action}\""))
            .send(body)
            .map_err(|e| unreachable(e.to_string()))?;
        let status = r.status().as_u16();
        let text = r
            .body_mut()
            .read_to_string()
            .map_err(|e| unreachable(e.to_string()))?;
        let doc = roxmltree::Document::parse(&text).ok();
        let leaves: Vec<(String, String)> = doc
            .iter()
            .flat_map(|d| d.descendants())
            .filter(|n| n.is_element() && !n.children().any(|c| c.is_element()))
            .map(|n| {
                (
                    n.tag_name().name().into(),
                    n.text().unwrap_or_default().trim().into(),
                )
            })
            .collect();
        if status != 200 {
            let g = |k: &str| {
                leaves
                    .iter()
                    .find(|l| l.0 == k)
                    .map_or("?", |l| l.1.as_str())
            };
            return Err(err(
                "device_rejected",
                t!(
                    "The speaker refused {action} (HTTP {status}, UPnP {code} {why})",
                    action = action,
                    status = status,
                    code = g("errorCode"),
                    why = g("errorDescription")
                ),
                t!("Try again; if it still fails, restart the speaker"),
            ));
        }
        Ok(leaves)
    }

    fn get(&self, r: Vec<(String, String)>, key: &str) -> String {
        r.into_iter()
            .find(|l| l.0 == key)
            .map(|l| l.1)
            .unwrap_or_default()
    }
    pub fn sink(&self) -> Result<Vec<String>> {
        let r = self.soap(self.cm.as_ref(), CM, "GetProtocolInfo", &[])?;
        Ok(self
            .get(r, "Sink")
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect())
    }
    pub fn volume(&self) -> Result<u32> {
        let r = self.soap(
            self.rc.as_ref(),
            RC,
            "GetVolume",
            &[("InstanceID", "0"), ("Channel", "Master")],
        )?;
        self.get(r, "CurrentVolume").parse().map_err(|_| {
            err(
                "device_rejected",
                t!("The speaker did not report its volume"),
                t!("Use the buttons on the speaker instead"),
            )
        })
    }
    pub fn set_volume(&self, v: u32) -> Result<()> {
        let v = v.to_string();
        self.soap(
            self.rc.as_ref(),
            RC,
            "SetVolume",
            &[
                ("InstanceID", "0"),
                ("Channel", "Master"),
                ("DesiredVolume", &v),
            ],
        )
        .map(drop)
    }
    pub fn transport(&self) -> Result<String> {
        let r = self.soap(
            Some(&self.avt),
            AVT,
            "GetTransportInfo",
            &[("InstanceID", "0")],
        )?;
        Ok(self.get(r, "CurrentTransportState"))
    }
    pub fn position(&self) -> Result<Position> {
        let r = self.soap(
            Some(&self.avt),
            AVT,
            "GetPositionInfo",
            &[("InstanceID", "0")],
        )?;
        let g = |k: &str| {
            r.iter()
                .find(|l| l.0 == k)
                .map(|l| l.1.clone())
                .unwrap_or_default()
        };
        let t = g("RelTime");
        Ok(Position {
            time: seconds(&t),
            text: seconds(&t).map(|_| t),
            uri: g("TrackURI"),
        })
    }
    pub fn play(&self, url: &str, protocol: &str) -> Result<()> {
        let _ = self.stop();
        let meta = format!(
            "<DIDL-Lite xmlns=\"urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
             xmlns:upnp=\"urn:schemas-upnp-org:metadata-1-0/upnp/\"><item id=\"1\" parentID=\"0\" restricted=\"0\">\
             <dc:title>EncoreCast</dc:title><upnp:class>object.item.audioItem.musicTrack</upnp:class>\
             <res protocolInfo=\"{}\">{}</res></item></DIDL-Lite>",
            escape(protocol),
            escape(url)
        );
        self.soap(
            Some(&self.avt),
            AVT,
            "SetAVTransportURI",
            &[
                ("InstanceID", "0"),
                ("CurrentURI", url),
                ("CurrentURIMetaData", &meta),
            ],
        )?;
        self.soap(
            Some(&self.avt),
            AVT,
            "Play",
            &[("InstanceID", "0"), ("Speed", "1")],
        )
        .map(drop)
    }
    pub fn stop(&self) -> Result<()> {
        self.soap(Some(&self.avt), AVT, "Stop", &[("InstanceID", "0")])
            .map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sanitised_onyx() {
        let r = parse(
            include_str!("../tests/fixtures/onyx.xml"),
            "http://192.0.2.10:8080/description.xml",
        )
        .unwrap();
        assert_eq!(
            (r.name.as_str(), r.model.as_str(), r.host()),
            ("Living Room", "HK Onyx", "192.0.2.10")
        );
        assert_eq!(r.avt, "http://192.0.2.10:8080/AVTransport/ctrl");
    }
    #[test]
    fn joins_urls() {
        assert_eq!(join("http://h:1/a/b.xml", "/c"), "http://h:1/c");
        assert_eq!(join("http://h:1/a/b.xml", "c"), "http://h:1/a/c");
        assert_eq!(join("http://h:1", "c"), "http://h:1/c");
        assert_eq!(join("http://h:1/a", "http://x/y"), "http://x/y");
    }
    #[test]
    fn reads_times() {
        assert_eq!(seconds("0:01:05"), Some(65));
        assert_eq!(seconds("01:00:00.500"), Some(3600));
        assert_eq!(seconds("NOT_IMPLEMENTED"), None);
    }
}
