//! 播放時量網路：分得出是音響的 Wi-Fi 不穩，還是電腦到路由器不穩。
use std::{
    collections::VecDeque,
    net::{IpAddr, Ipv4Addr},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, Ordering::Relaxed},
    },
    thread,
    time::{Duration, Instant},
};
use windows::Win32::{
    NetworkManagement::IpHelper::{
        FreeMibTable, GetBestInterface, GetIpForwardTable2, ICMP_ECHO_REPLY, IcmpCloseHandle,
        IcmpCreateFile, IcmpSendEcho, MIB_IPFORWARD_TABLE2,
    },
    Networking::WinSock::AF_INET,
};

/// 最近一分鐘，每秒一次。
const KEEP: usize = 60;
/// 一分鐘內幾次沒回應或太慢就算不穩；實測斷音時約 3–5 次，正常時 0 次。
const BAD: usize = 3;
const SLOW_MS: u32 = 150;
const TIMEOUT_MS: u32 = 700;
const NAMES: [&str; 4] = ["unknown", "good", "speaker", "computer"];

type Log = VecDeque<Option<u32>>;

fn judge(speaker: &Log, router: &Log) -> u8 {
    let bad = |l: &Log| l.iter().filter(|r| r.is_none_or(|ms| ms > SLOW_MS)).count() >= BAD;
    // 從沒回應過的裝置可能只是不理會測試，不能當成網路不穩。
    let answers = |l: &Log| l.iter().any(Option::is_some);
    if !answers(speaker) || speaker.len() < 5 {
        0
    } else if !bad(speaker) {
        1
    } else if answers(router) && bad(router) {
        3
    } else {
        2
    }
}

/// 來回毫秒數；沒回應是 None。
fn ping(to: Ipv4Addr) -> Option<u32> {
    let data = [0u8; 32];
    // 回覆區要放得下結構、資料與 8 位元組的錯誤訊息；用 u64 確保對齊。
    let mut reply = [0u64; 16];
    unsafe {
        let h = IcmpCreateFile().ok()?;
        let n = IcmpSendEcho(
            h,
            u32::from_ne_bytes(to.octets()),
            data.as_ptr().cast(),
            data.len() as u16,
            None,
            reply.as_mut_ptr().cast(),
            size_of_val(&reply) as u32,
            TIMEOUT_MS,
        );
        let _ = IcmpCloseHandle(h);
        let r = &*reply.as_ptr().cast::<ICMP_ECHO_REPLY>();
        (n > 0 && r.Status == 0).then_some(r.RoundTripTime)
    }
}

/// 通往音響那張網路卡的路由器；VPN 的不算。
fn router(speaker: Ipv4Addr) -> Option<Ipv4Addr> {
    unsafe {
        let mut card = 0;
        if GetBestInterface(u32::from_ne_bytes(speaker.octets()), &mut card) != 0 {
            return None;
        }
        let mut table: *mut MIB_IPFORWARD_TABLE2 = std::ptr::null_mut();
        GetIpForwardTable2(AF_INET, &mut table).ok().ok()?;
        let rows =
            std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        let hop = rows
            .iter()
            .filter(|r| r.InterfaceIndex == card && r.DestinationPrefix.PrefixLength == 0)
            .map(|r| Ipv4Addr::from(r.NextHop.Ipv4.sin_addr.S_un.S_addr.to_ne_bytes()))
            .find(|ip| !ip.is_unspecified());
        FreeMibTable(table.cast());
        hop
    }
}

pub struct Watch {
    now: Arc<AtomicU8>,
    stop: Arc<AtomicBool>,
}
impl Watch {
    /// 另開一條執行，等回應時不卡住播放監看。
    pub fn start(host: &str) -> Self {
        let me = Self {
            now: Arc::default(),
            stop: Arc::default(),
        };
        if let Ok(IpAddr::V4(speaker)) = host.parse() {
            let (now, stop) = (me.now.clone(), me.stop.clone());
            thread::spawn(move || {
                let router = router(speaker);
                let (mut a, mut b) = (Log::new(), Log::new());
                while !stop.load(Relaxed) {
                    let at = Instant::now();
                    for (log, ms) in [(&mut a, ping(speaker)), (&mut b, router.and_then(ping))] {
                        log.push_back(ms);
                        if log.len() > KEEP {
                            log.pop_front();
                        }
                    }
                    now.store(judge(&a, &b), Relaxed);
                    thread::sleep(Duration::from_secs(1).saturating_sub(at.elapsed()));
                }
            });
        }
        me
    }
    pub fn state(&self) -> &'static str {
        NAMES[self.now.load(Relaxed) as usize]
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn log(lost: usize, slow: usize) -> Log {
        let mut l: Log = vec![Some(5); KEEP - lost - slow].into();
        l.extend(vec![None; lost]);
        l.extend(vec![Some(300); slow]);
        l
    }
    #[test]
    fn says_which_part_is_unstable() {
        let name = |a: &Log, b: &Log| NAMES[judge(a, b) as usize];
        let good = log(0, 0);
        assert_eq!(name(&good, &good), "good");
        assert_eq!(name(&log(2, 0), &good), "good", "偶爾掉一次不提醒");
        assert_eq!(name(&log(2, 1), &good), "speaker");
        assert_eq!(name(&log(5, 0), &log(4, 0)), "computer");
        assert_eq!(name(&log(5, 0), &log(KEEP, 0)), "speaker", "路由器不回應");
        assert_eq!(name(&log(KEEP, 0), &good), "unknown");
        assert_eq!(name(&Log::new(), &good), "unknown");
    }
    #[test]
    fn pings_this_computer() {
        assert!(ping(Ipv4Addr::LOCALHOST).is_some());
        assert!(ping(Ipv4Addr::new(192, 0, 2, 1)).is_none());
    }
    #[test]
    #[ignore = "要有真的網路"]
    fn finds_router() {
        let ip = std::env::var("ENCORECAST_TEST_IP")
            .unwrap()
            .parse()
            .unwrap();
        let r = router(ip).expect("找不到路由器");
        assert!(ping(r).is_some());
    }
}
