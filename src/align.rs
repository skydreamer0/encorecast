//! 用麥克風量延遲：同時錄下電腦送出的聲音與房間裡的聲音，比對差多久。
//! 直接用正在播的音樂，不需要測試音。錄音只留在記憶體，不存檔。
use crate::{
    audio,
    error::{Result, err},
};
use std::{f64::consts::PI, thread, time::Duration};

/// 藍牙麥克風只有 16 kHz，兩邊都用這個就夠（每格 0.06 毫秒）。
pub const RATE: usize = 16000;

type C = (f64, f64);
fn mul(a: C, b: C) -> C {
    (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0)
}

/// 快速傅立葉轉換；長度必須是 2 的次方。
fn fft(x: &mut [C], inverse: bool) {
    let n = x.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            x.swap(i, j);
        }
    }
    let sign = if inverse { 1.0 } else { -1.0 };
    let mut len = 2;
    while len <= n {
        let half = len / 2;
        let turn: Vec<C> = (0..half)
            .map(|k| {
                let a = sign * 2.0 * PI * k as f64 / len as f64;
                (a.cos(), a.sin())
            })
            .collect();
        for block in x.chunks_mut(len) {
            for k in 0..half {
                let (a, b) = (block[k], mul(block[k + half], turn[k]));
                block[k] = (a.0 + b.0, a.1 + b.1);
                block[k + half] = (a.0 - b.0, a.1 - b.1);
            }
        }
        len *= 2;
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Peak {
    pub ms: f64,
    /// 比雜訊高幾倍；約 10 以上才可信
    pub strength: f64,
}

/// `mic` 在 `from..to` 這段，和 `sent` 往前推每一種延遲的相似度。
fn similar(
    sent: &[f32],
    mic: &[f32],
    from: usize,
    to: usize,
    max: usize,
    band: (f64, f64),
    rate: f64,
) -> Vec<f64> {
    let start = from.saturating_sub(max);
    let n = ((to - start) * 2).next_power_of_two();
    let load = |s: &[f32], a: usize| {
        let mut v = vec![(0.0, 0.0); n];
        for i in a..to {
            v[i - start].0 = f64::from(s[i]);
        }
        fft(&mut v, false);
        v
    };
    let (a, mut b) = (load(sent, start), load(mic, from));
    for (i, (a, b)) in a.iter().zip(&mut b).enumerate() {
        let hz = i.min(n - i) as f64 * rate / n as f64;
        let c = mul((a.0, -a.1), *b);
        let size = c.0.hypot(c.1);
        *b = if (band.0..band.1).contains(&hz) && size > 1e-12 {
            (c.0 / size, c.1 / size)
        } else {
            (0.0, 0.0)
        };
    }
    fft(&mut b, true);
    b[..max].iter().map(|x| x.0).collect()
}

fn peaks(mut c: Vec<f64>, rate: f64, near: usize) -> Vec<Peak> {
    let mean = c.iter().sum::<f64>() / c.len().max(1) as f64;
    c.iter_mut().for_each(|x| *x -= mean);
    let noise = (c.iter().map(|x| x * x).sum::<f64>() / c.len().max(1) as f64).sqrt();
    let mut out = vec![];
    for _ in 0..5 {
        let Some((i, v)) = c
            .iter()
            .copied()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(&b.1))
        else {
            break;
        };
        out.push(Peak {
            ms: i as f64 * 1000.0 / rate,
            strength: v / noise.max(1e-30),
        });
        // 同一個聲音附近的回音不重複計算。
        let end = (i + near).min(c.len());
        c[i.saturating_sub(near)..end].fill(f64::MIN);
    }
    out
}

/// 找出 `mic` 比 `sent` 慢多久，依強度排列。只看人聲附近的頻率，並忽略各頻率的大小聲。
/// 分成一秒一段再合併，兩邊時鐘有一點快慢也不影響。
pub fn delays(sent: &[f32], mic: &[f32], window: usize) -> Vec<Peak> {
    let len = sent.len().min(mic.len());
    let max = len.saturating_sub(window);
    let mut sum = vec![0.0; max];
    for k in 0..window / RATE {
        let from = max + k * RATE;
        let c = similar(
            sent,
            mic,
            from,
            from + RATE,
            max,
            (200.0, 3600.0),
            RATE as f64,
        );
        sum.iter_mut().zip(c).for_each(|(s, c)| *s += c * c);
    }
    peaks(sum, RATE as f64, RATE / 50)
}

/// 錄一段聲音，依時間戳放好位置，漏掉的地方留白。
fn record(id: &str, loopback: bool, t0: f64, secs: usize) -> windows::core::Result<Vec<f32>> {
    use windows::Win32::Media::Audio::*;
    let mut out = vec![0.0; secs * RATE];
    let format = WAVEFORMATEX {
        wFormatTag: 3,
        nChannels: 1,
        nSamplesPerSec: RATE as u32,
        nAvgBytesPerSec: RATE as u32 * 4,
        nBlockAlign: 4,
        wBitsPerSample: 32,
        cbSize: 0,
    };
    let mut flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
    if loopback {
        flags |= AUDCLNT_STREAMFLAGS_LOOPBACK;
    }
    unsafe {
        let c = audio::client(id)?;
        c.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            flags,
            10_000_000,
            0,
            &format,
            None,
        )?;
        let r: IAudioCaptureClient = c.GetService()?;
        let mut next = None::<i64>;
        c.Start()?;
        while audio::now() < t0 + secs as f64 + 0.3 {
            while r.GetNextPacketSize()? > 0 {
                let (mut data, mut n, mut f, mut at) = (std::ptr::null_mut(), 0, 0, 0u64);
                r.GetBuffer(&mut data, &mut n, &mut f, None, Some(&mut at))?;
                if f & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 == 0 {
                    let s = std::slice::from_raw_parts(data as *const f32, n as usize);
                    // 藍牙的時間戳會抖動，所以接著放；差很多（真的漏了）才重新定位。
                    let due = ((at as f64 / 1e7 - t0) * RATE as f64).round() as i64;
                    let from = match next {
                        Some(k) if (due - k).abs() < RATE as i64 / 20 => k,
                        _ => due,
                    };
                    next = Some(from + i64::from(n));
                    for (i, v) in s.iter().enumerate() {
                        if let Ok(k) = usize::try_from(from + i as i64)
                            && k < out.len()
                        {
                            out[k] = *v;
                        }
                    }
                }
                r.ReleaseBuffer(n)?;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let _ = c.Stop();
    }
    Ok(out)
}

/// 錄 `max + window` 秒的（來源, 麥克風）。
fn hear(source: &str, mic: &str, max: usize, window: usize) -> Result<(Vec<f32>, Vec<f32>)> {
    let (t0, secs) = (audio::now() + 0.5, max + window);
    let s = source.to_string();
    let sent = thread::spawn(move || record(&s, true, t0, secs));
    let mic = record(mic, false, t0, secs);
    let sent = sent.join().expect("錄音執行緒");
    match (sent, mic) {
        (Ok(a), Ok(b)) => Ok((a, b)),
        (Err(e), _) | (_, Err(e)) => Err(err(
            "audio_failed",
            t!("Could not record: {why}", why = e),
            t!("Make sure the microphone is connected and Windows lets desktop apps use it"),
        )),
    }
}

/// 前後兩半各算一次，結果一致才算數；湊巧或延遲正在變時就會不同。
fn steady(sent: &[f32], mic: &[f32], window: usize, range: (f64, f64)) -> Option<f64> {
    let half = window / 2;
    let len = sent.len().min(mic.len());
    let best = |end: usize| {
        let mut all = delays(&sent[..end], &mic[..end], half);
        all.retain(|p| p.ms >= range.0 && p.ms < range.1);
        let top = all.first()?;
        // 重複的歌曲段落會有好幾個差不多強的位置，分不出來就不採信；附近的是房間反射，不算。
        let rival = all
            .iter()
            .find(|p| (p.ms - top.ms).abs() > 80.0)
            .map_or(0.0, |p| p.strength);
        (top.strength > 5.0 && top.strength > rival * 1.4).then_some(top.ms)
    };
    let (a, b) = (best(len - half)?, best(len)?);
    ((a - b).abs() < 15.0).then_some((a + b) / 2.0)
}

/// 音響比電腦送出慢幾毫秒。錄 23 秒。
pub fn speaker(source: &str, mic: &str) -> Result<f64> {
    if audio::fake() {
        return Ok(3600.0);
    }
    let (sent, mic) = hear(source, mic, 11, 12)?;
    steady(&sent, &mic, 12 * RATE, (300.0, 10_500.0)).ok_or_else(|| {
        err(
            "not_heard",
            t!("The microphone could not hear the speaker clearly"),
            t!("Move the microphone closer to the speaker, play music with a clear beat, and try again"),
        )
    })
}

/// 延遲設為 `delay` 的輸出實際慢幾毫秒。錄 `delay` 再加約 9 秒。
pub fn output(source: &str, mic: &str, delay: f64) -> Result<f64> {
    if audio::fake() {
        return Ok(delay + 80.0);
    }
    let max = (delay / 1000.0).ceil() as usize + 1;
    let (sent, mic) = hear(source, mic, max, 8)?;
    steady(&sent, &mic, 8 * RATE, (delay, delay + 600.0)).ok_or_else(|| {
        err(
            "not_heard",
            t!("The microphone could not hear this output clearly"),
            t!("Turn this output up a little or move the microphone closer, then try again"),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;
    #[test]
    fn finds_two_speakers_in_a_noisy_room() {
        let mut seed = 1u64;
        let mut rnd = || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 40) as f32 / (1u64 << 24) as f32 - 0.5
        };
        let n = RATE * 6;
        let sent: Vec<f32> = (0..n).map(|_| rnd()).collect();
        let (a, b) = (RATE * 2 + 80, RATE + 7);
        let mic: Vec<f32> = (0..n)
            .map(|i| {
                let at = |d: usize| if i >= d { sent[i - d] } else { 0.0 };
                at(a) * 0.3 + at(b) * 0.2 + rnd() * 0.5
            })
            .collect();
        let p = delays(&sent, &mic, RATE * 3);
        assert!((p[0].ms - 2005.0).abs() < 0.2, "{p:?}");
        assert!((p[1].ms - 1000.44).abs() < 0.2, "{p:?}");
        assert!(p[1].strength > 10.0 && p[2].strength < 8.0, "{p:?}");
        let all = (300.0, 9000.0);
        // 兩個一樣強的位置（像重複的歌曲段落）分不出來，不能亂猜。
        let twin: Vec<f32> = (0..n)
            .map(|i| {
                let at = |ms: usize| i.checked_sub(ms * RATE / 1000).map_or(0.0, |k| sent[k]);
                at(1000) + at(2005)
            })
            .collect();
        assert_eq!(steady(&sent, &twin, RATE * 3, all), None);
        let far = steady(&sent, &mic, RATE * 3, (1500.0, 9000.0)).unwrap();
        assert!((far - 2005.0).abs() < 0.2);
        // 指定範圍時，不會被比較大聲的那一台蓋過。
        let near = steady(&sent, &mic, RATE * 3, (900.0, 1500.0)).unwrap();
        assert!((near - 1000.44).abs() < 0.2);
        let other: Vec<f32> = (0..n).map(|_| rnd()).collect();
        assert_eq!(
            steady(&sent, &other, RATE * 3, all),
            None,
            "沒關係的聲音不能算數"
        );
    }
    /// 真實裝置，只錄不播：ENCORECAST_FROM、ENCORECAST_MIC 填名稱。
    #[test]
    #[ignore]
    fn room_trial() {
        let from = audio::pick(Some(&std::env::var("ENCORECAST_FROM").unwrap())).unwrap();
        let mic = audio::pick_mic(&std::env::var("ENCORECAST_MIC").unwrap()).unwrap();
        println!("麥克風：{}", mic.name);
        let t = Instant::now();
        println!(
            "{:?}，{:.0} 秒",
            speaker(&from.id, &mic.id),
            t.elapsed().as_secs_f32()
        );
    }
    /// 不用麥克風：直接比對來源與輸出的訊號，確認設定的延遲有做到。ENCORECAST_TO 填輸出名稱。
    #[test]
    #[ignore]
    fn wire_trial() {
        let id = |k| audio::pick(Some(&std::env::var(k).unwrap())).unwrap().id;
        let (from, to) = (id("ENCORECAST_FROM"), id("ENCORECAST_TO"));
        let t0 = audio::now() + 0.5;
        let sent = thread::spawn(move || record(&from, true, t0, 14).unwrap());
        let got = record(&to, true, t0, 14).unwrap();
        let sent = sent.join().unwrap();
        let top = |s: &[f32]| s.iter().fold(0f32, |m, x| m.max(x.abs()));
        println!("來源最大 {:.4}，輸出最大 {:.6}", top(&sent), top(&got));
        for p in delays(&sent, &got, RATE * 8).iter().take(3) {
            println!("慢 {:.2} ms，強度 {:.0}", p.ms, p.strength);
        }
    }

    /// 診斷：同一段錄音用不同長度比對。
    #[test]
    #[ignore]
    fn diag_trial() {
        let from = audio::pick(Some(&std::env::var("ENCORECAST_FROM").unwrap())).unwrap();
        let mic = audio::pick_mic(&std::env::var("ENCORECAST_MIC").unwrap()).unwrap();
        let (a, b) = hear(&from.id, &mic.id, 9, 30).unwrap();
        let rms = |s: &[f32]| (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt();
        println!("來源 {:.4} 麥克風 {:.5}", rms(&a), rms(&b));
        for (from_s, w) in [
            (0, 6),
            (6, 6),
            (12, 6),
            (18, 6),
            (24, 6),
            (0, 12),
            (12, 12),
            (0, 20),
            (10, 20),
            (0, 30),
        ] {
            let r = from_s * RATE..(from_s + 9 + w) * RATE;
            let p = delays(&a[r.clone()], &b[r.start..r.end], w * RATE);
            let top: Vec<_> = p
                .iter()
                .take(3)
                .map(|p| format!("{:.1}({:.1})", p.ms, p.strength))
                .collect();
            println!("第 {from_s} 秒起 {w} 秒：{}", top.join("  "));
        }
    }
}
