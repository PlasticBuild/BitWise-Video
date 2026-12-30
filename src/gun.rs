use super::*;
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Counts {
    pub fired: usize,
    pub hits: usize,
}
impl Counts {
    pub fn accuracy(self) -> Option<u8> {
        (self.fired >= 5 && self.hits > 0)
            .then(|| ((100 * self.hits + self.fired / 2) / self.fired) as u8)
    }
}
pub fn profile(path: &str) -> Option<bool> {
    match lab::game_title(path)? {
        "Battlefield 6" | "Battlefield" | "Battlefield 2042" => Some(true),
        "Call of Duty" | "Warzone" => Some(false),
        _ => None,
    }
}
const SIDE: usize = 144;
const AREA: usize = SIDE * SIDE;
const DIGITS: [&[u8; 70]; 20] = [
    b"0699971597689688008988703979870774887392488887049899304869844870699971",
    b"8999500335950000395000039500003950000395000039500003950066798766777776",
    b"0799970697679587000861000087000489404898405995100882000088444448999998",
    b"1799982797569777000580000059002779700277970000069760005879645982689872",
    b"0005991002999100798910397791188269169406919966895999999711117920000681",
    b"3334442899999688333328700000885554079899960000069100004988100594987796",
    b"0496000079300029800006986640898889598100689700058970005889545982799982",
    b"8999998777779800003960000793000398100079300039810007940002981000794000",
    b"1699982797669797000699700058796569769999969821178970005888433883899984",
    b"1699982697669787000588800058881016959999980577896000059400018920003961",
    b"2688874894349988003998700669880344988060598834059888105989500495999997",
    b"3578970887998010289700028970002898100289810028981003898100389810038971",
    b"0689884694347969100691200069000039722139812238821128832127942227999999",
    b"2789884894447989101591100059003668600255860000059661004989212696999998",
    b"0005997000889700492870077087039308707800874950187799889944445982211187",
    b"8999998895444489200008922332897779943100590000059661005989201595999998",
    b"4899984994447998000469811110997999898101699810059880005988100697999897",
    b"5998989244448910001870000394000078100019600005930111891022495222289322",
    b"3788984894338998000699800069586668558666869811169982116998211696999997",
    b"4799974883337998000699800069880016989999891333259220006988000696999897",
];
fn normalize(v: &mut [f32; 70]) -> bool {
    let mean = v.iter().sum::<f32>() / 70.;
    let mut sum = 0.;
    for x in v.iter_mut() {
        *x -= mean;
        sum += *x * *x;
    }
    if sum < 0.1 {
        return false;
    }
    let scale = sum.sqrt().recip();
    for x in v.iter_mut() {
        *x *= scale
    }
    true
}
fn digit(buf: &[u8], bf: bool, left: usize, narrow: bool) -> Option<(u8, f32)> {
    static MODEL: OnceLock<[[f32; 70]; 20]> = OnceLock::new();
    let model = MODEL.get_or_init(|| {
        DIGITS.map(|code| {
            let mut f = code.map(|b| (b - b'0') as f32);
            normalize(&mut f);
            f
        })
    });
    let (w, h, y) = if bf {
        (22, 32, 65)
    } else {
        (if narrow { 12 } else { 20 }, 36, 72)
    };
    let mut scores = [0f32; 10];
    for x in left - 1..=left + 1 {
        let mut f = [0f32; 70];
        for row in 0..10 {
            for col in 0..7 {
                let (l, r, t, b) = (
                    x + col * w / 7,
                    x + (col + 1) * w / 7,
                    y + row * h / 10,
                    y + (row + 1) * h / 10,
                );
                let mut sum = 0;
                for n in t..b {
                    for px in &buf[n * SIDE + l..n * SIDE + r] {
                        sum += *px as u32;
                    }
                }
                f[row * 7 + col] = sum as f32 / ((b - t) * (r - l)) as f32;
            }
        }
        if f.iter().copied().fold(0., f32::max) < 65. || !normalize(&mut f) {
            continue;
        }
        for d in 0..10 {
            if !bf && (d == 1) != narrow {
                continue;
            }
            let v = f
                .iter()
                .zip(&model[if bf { d } else { 10 + d }])
                .map(|(a, b)| a * b)
                .sum::<f32>();
            scores[d] = scores[d].max(v);
        }
    }
    let (d, &s) = scores
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))?;
    (s > 0.76).then_some((d as u8, s))
}
fn magazine(frame: &[u8], bf: bool) -> Option<u8> {
    if bf {
        for shift in [0, 7] {
            if let (Some((ones, _)), Some((tens, _))) = (
                digit(frame, true, 64 + shift, false),
                digit(frame, true, 37 + shift, false),
            ) {
                return Some(10 * tens + ones);
            }
        }
        return None;
    }
    let (ones, _) = digit(frame, false, 57, false).or_else(|| digit(frame, false, 65, true))?;
    let tens = if let Some((d, _)) = digit(frame, false, if ones == 1 { 41 } else { 33 }, false) {
        d
    } else if digit(frame, false, if ones == 1 { 51 } else { 43 }, true).is_some() {
        1
    } else if (74..106).filter(|y| frame[y * SIDE + 51] > 205).count() < 7 {
        0
    } else {
        return None;
    };
    Some(10 * tens + ones)
}
fn marker(buf: &[u8]) -> usize {
    let mut pos = 0;
    for sign in [-1isize, 1] {
        let mut best = 0;
        let mut extent = 0;
        for offset in -16..=16 {
            let mut arms = [0; 2];
            let mut radius = 0;
            for (side, dir) in [-1isize, 1].into_iter().enumerate() {
                let mut run = 0;
                for r in 9..47 {
                    let x = 72 + dir * r;
                    let y = 72 + offset + dir * sign * r;
                    let i = (y * 144 + x) as usize;
                    let level = buf[i] as i32;
                    if level > 150
                        && level - (buf[i - 4 * SIDE] as i32 + buf[i + 4 * SIDE] as i32) / 2 > 36
                    {
                        run += 1;
                        if run >= 4 {
                            radius = radius.max(r);
                        }
                    } else {
                        run = 0;
                    }
                    arms[side] = arms[side].max(run);
                }
            }
            let score = arms[0].min(arms[1]);
            if score > best {
                best = score;
                extent = radius;
            }
        }
        if best < 5 {
            return 0;
        }
        pos += extent;
    }
    pos as usize / 2
}
#[derive(Serialize, Deserialize)]
pub struct Signal {
    ammo: Option<u8>,
    radius: usize,
}
fn read(mut out: impl Read, bf: bool) -> std::io::Result<Vec<u8>> {
    let mut signals = vec![];
    let mut frame = vec![0; AREA * 2];
    for _ in 0..4320 {
        if out.read(&mut frame[..1])? == 0 {
            break;
        }
        out.read_exact(&mut frame[1..])?;
        signals.push(Signal {
            ammo: magazine(&frame[AREA..], bf),
            radius: marker(&frame[..AREA]),
        });
        review::frames(signals.len());
    }
    Ok(serde_json::to_vec(&signals)?)
}
pub fn bf_frames(out: std::process::ChildStdout) -> std::io::Result<Vec<u8>> {
    read(out, true)
}
pub fn cod_frames(out: std::process::ChildStdout) -> std::io::Result<Vec<u8>> {
    read(out, false)
}
fn estimate(data: &[Signal], excluded: &[usize]) -> Counts {
    let mut shots = Vec::new();
    let mut flashes = Vec::new();
    let mut last: Option<(usize, u8)> = None;
    let mut prior = 0;
    let mut recent = None;
    let mut chain = Vec::new();
    let flush = |shots: &mut Vec<usize>, chain: &mut Vec<usize>| {
        if chain.len() >= 3 && chain.first() != chain.last() {
            shots.append(chain);
        }
        chain.clear();
    };
    for (i, s) in data.iter().enumerate() {
        if excluded
            .iter()
            .any(|&tick| i >= tick.saturating_mul(12).saturating_sub(8) && i <= tick * 12 + 24)
        {
            last = None;
            flush(&mut shots, &mut chain);
            continue;
        }
        if s.radius > 0
            && (prior == 0 || s.radius >= prior + 5)
            && recent.is_none_or(|prev| i >= prev + 2)
        {
            flashes.push(i);
            recent = Some(i);
        }
        prior = s.radius;
        let Some(ammo) = s.ammo else { continue };
        if let Some((at, n)) = last {
            let gap = i - at;
            if gap > 10 || ammo > n || n - ammo > 5 || (n - ammo) as usize > gap + 1 {
                flush(&mut shots, &mut chain)
            } else if n > ammo {
                let delta = (n - ammo) as usize;
                for k in 1..=delta {
                    chain.push(at + (k * gap).div_ceil(delta));
                }
            }
        }
        last = Some((i, ammo));
    }
    flush(&mut shots, &mut chain);
    let mut hits = 0;
    let mut next = 0;
    for &shot in &shots {
        while next < flashes.len() && flashes[next] + 1 < shot {
            next += 1
        }
        if next < flashes.len() && flashes[next] <= shot + 6 {
            hits += 1;
            next += 1;
        }
    }
    Counts {
        fired: shots.len(),
        hits,
    }
}
pub fn scan(path: &str, bf: bool, excluded: &[usize]) -> R<Counts> {
    let x = if bf { 1750 } else { 1640 };
    let filter=format!("fps=24,scale=1920:1080:flags=fast_bilinear,split=2[a][b];[a]crop=144:144:888:468,format=rgb24,extractplanes=r[c];[b]crop=144:144:{x}:894,format=gray[d];[c][d]vstack");
    let bytes = run_media(
        0,
        &[
            "-threads",
            "2",
            "-filter_threads",
            "1",
            "-i",
            path,
            "-map",
            "0:v:0",
            "-an",
            "-t",
            "180",
            "-vf",
            &filter,
            "-frames:v",
            "4320",
            "-threads",
            "1",
            "-f",
            "rawvideo",
            "pipe:1",
        ],
        false,
        Some(if bf { bf_frames } else { cod_frames }),
    )?;
    let data: Vec<Signal> = serde_json::from_slice(&bytes)?;
    if data.is_empty() {
        return Err("No frames".into());
    }
    Ok(estimate(&data, excluded))
}
#[test]
fn ammo_tracking() {
    let samples: Vec<_> = [30, 29, 28, 27, 27, 30, 29, 28, 27, 27]
        .into_iter()
        .enumerate()
        .map(|(i, n)| Signal {
            ammo: Some(n),
            radius: if i == 2 || i == 7 { 27 } else { 0 },
        })
        .collect();
    let tally = estimate(&samples, &[]);
    assert_eq!((tally.fired, tally.hits), (6, 2));
    assert_eq!(tally.accuracy(), Some(33));
    assert_eq!(estimate(&samples, &[0]).fired, 0);
    montage::check();
    for file in ["HUD_TEST_FILE", "HUD_TEST_COD"] {
        if let Ok(path) = std::env::var(file) {
            STATE.get_or_init(Default::default);
            let r = hud::scan(&path).unwrap();
            println!("{file} {:?} deaths {:?}", r.shots, r.deaths);
            assert!(r
                .shots
                .is_some_and(|s| s.fired > 10 && s.hits > 0 && s.hits <= s.fired));
        }
    }
}
