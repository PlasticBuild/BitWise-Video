use super::*;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
#[derive(Default, Clone)]
pub struct Meter {
    pub forecast: Option<(u64, u64)>,
    pub work: f64,
    pub verify_at: Option<f64>,
    tick: Option<Instant>,
    pub time: f64,
    pub duration: f64,
    pub speed: f64,
    pub fps: f64,
    pub bytes: u64,
    pub frame: u64,
    pub src: u64,
    pub format: String,
    pub codec: String,
    pub rate: u32,
    pub trail: VecDeque<f64>,
}
static METER: OnceLock<Mutex<Meter>> = OnceLock::new();
pub fn meter() -> &'static Mutex<Meter> {
    METER.get_or_init(|| Mutex::new(Meter::default()))
}
pub fn reset() {
    *meter().lock().unwrap() = Meter {
        tick: Some(Instant::now()),
        ..Default::default()
    }
}
pub fn start(j: &Job, rate: u32) {
    let bounds = forecast(j, &state().lock().unwrap().d.jobs);
    let mut m = meter().lock().unwrap();
    m.forecast = bounds;
    m.verify_at = None;
    m.rate = rate;
    m.codec = j.codec.clone();
    m.time = 0.;
    m.bytes = 0;
    m.frame = 0;
    m.fps = 0.;
    m.speed = 0.;
    m.trail.clear()
}
pub fn parse(reader: impl Read) {
    let mut point = Meter::default();
    for l in BufReader::new(reader).lines().map_while(Result::ok) {
        let Some((k, v)) = l.split_once('=') else {
            continue;
        };
        let val = v
            .trim()
            .trim_end_matches('x')
            .parse::<f64>()
            .unwrap_or_default()
            .max(0.);
        match k {
            "out_time_us" => point.time = val / 1e6,
            "fps" => point.fps = val,
            "frame" => point.frame = val as u64,
            "speed" => point.speed = val,
            "total_size" => point.bytes = val as u64,
            "progress" => {
                let mut m = meter().lock().unwrap();
                m.time = point.time;
                m.frame = point.frame;
                m.fps = point.fps;
                m.bytes = point.bytes;
                m.speed = point.speed;
                if m.trail.len() >= 52 {
                    m.trail.pop_front();
                }
                m.trail.push_back(point.fps);
            }
            _ => (),
        }
    }
}
fn stamp(n: f64) -> String {
    let s = n as u64;
    format!("{:02}:{:02}", s / 60, s % 60)
}
pub fn tick_work(running: bool) {
    let mut m = meter().lock().unwrap();
    let now = Instant::now();
    if let Some(last) = m.tick.replace(now) {
        if running {
            m.work += now.duration_since(last).as_secs_f64();
        }
    }
}
fn median(values: &mut [f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let half = values.len() / 2;
    Some(*values.select_nth_unstable_by(half, f64::total_cmp).1)
}
fn remaining(s: &State, m: &Meter) -> (Option<f64>, Option<f64>) {
    let active = s.active.and_then(|i| s.d.jobs.get(i));
    let mut waiting = s.d.jobs.iter().filter(|j| j.status == "Queued");
    let Some(target) = active.or_else(|| waiting.clone().next()) else {
        return (None, None);
    };
    let mut past: Vec<_> =
        s.d.jobs
            .iter()
            .filter(|j| done(j) && j.seconds > 0. && j.elapsed > 0 && j.action == target.action)
            .collect();
    past.sort_unstable_by_key(|j| {
        (
            j.opt.codec != target.opt.codec,
            j.opt.speed != target.opt.speed,
            std::cmp::Reverse(j.time),
        )
    });
    past.truncate(15);
    let mut totals = vec![];
    let mut rates = vec![];
    let mut checks = vec![];
    for j in past {
        let t = if j.work_seconds > 0. {
            j.work_seconds
        } else {
            j.elapsed as f64
        };
        totals.push(t);
        rates.push(t / j.seconds);
        if j.verify_seconds > 0. {
            checks.push(j.verify_seconds / j.seconds)
        }
    }
    let typical = median(&mut totals);
    let rate = median(&mut rates);
    let full = if m.duration > 0. {
        rate.map(|r| r * m.duration)
    } else {
        typical
    };
    let verify = median(&mut checks)
        .map(|r| r * m.duration)
        .unwrap_or_else(|| full.unwrap_or(m.duration) * 0.18);
    let current = active.and_then(|_| {
        if let Some(start) = m.verify_at {
            Some((verify - (m.work - start)).max(1.))
        } else if s.stage.starts_with("Encoding") && m.speed > 0. && m.duration > 0. {
            Some(((m.duration - m.time).max(0.) / m.speed + verify).max(1.))
        } else {
            full.map(|n| (n - m.work).max(1.))
        }
    });
    if active.is_some() && current.is_none() {
        return (None, None);
    }
    let fallback = typical.or_else(|| current.map(|n| n + m.work));
    let queue = waiting.try_fold(current.unwrap_or(0.), |sum, j| {
        let cost = if j.seconds > 0. {
            rate.map(|r| r * j.seconds).or(fallback)
        } else {
            fallback
        };
        cost.map(|t| sum + t)
    });
    (current, queue)
}
fn eta_time(n: Option<f64>) -> String {
    let Some(n) = n else {
        return "Learning…".into();
    };
    let sec = n.ceil().max(1.) as u64;
    if sec >= 86400 {
        format!("{}d {}h", sec / 86400, sec % 86400 / 3600)
    } else if sec >= 3600 {
        format!("{}h {:02}m", sec / 3600, sec % 3600 / 60)
    } else if sec >= 60 {
        format!("{}m {:02}s", sec / 60, sec % 60)
    } else {
        format!("{sec}s")
    }
}
pub fn eta(s: &State, m: &Meter, held: bool) -> String {
    if held {
        return "Estimates paused".into();
    }
    let (current, queue) = remaining(s, m);
    if s.active.is_none() {
        return format!("Queue ~{}", eta_time(queue));
    }
    format!(
        "Clip ~{}    ·    Queue ~{}",
        eta_time(current),
        eta_time(queue)
    )
}
#[test]
fn queue_includes_active_once() {
    let mut s = State::default();
    let mut j = Job::default();
    j.status = "Replaced".into();
    j.action = "Convert".into();
    j.seconds = 60.;
    j.elapsed = 120;
    j.verify_seconds = 12.;
    s.d.jobs.push(j.clone());
    j.status = "Running".into();
    s.d.jobs.push(j.clone());
    s.active = Some(1);
    j.status = "Queued".into();
    j.seconds = 0.;
    s.d.jobs.push(j);
    s.stage = "Encoding".into();
    let mut m = Meter {
        duration: 60.,
        time: 40.,
        speed: 2.,
        ..Default::default()
    };
    assert_eq!(remaining(&s, &m), (Some(22.), Some(142.)));
    m.verify_at = Some(50.);
    m.work = 55.;
    assert_eq!(remaining(&s, &m), (Some(7.), Some(127.)));
    assert!(eta(&s, &m, true).contains("paused"));
    assert_eq!(eta_time(Some(3700.)), "1h 01m");
}
pub fn percent(m: &Meter) -> i32 {
    ((m.time / m.duration.max(0.001) * 100.).clamp(0., 100.)) as i32
}
#[derive(Default)]
struct Cache {
    wanted: Vec<(String, String, u32)>,
    images: VecDeque<(String, Vec<u8>)>,
}
static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
fn cache() -> &'static Mutex<Cache> {
    CACHE.get_or_init(|| Mutex::new(Cache::default()))
}
fn cache_limit() -> usize {
    if HIGH_RAM.load(SeqCst) {
        4
    } else if BUDGET.load(SeqCst) > 0 {
        24
    } else {
        96
    }
}
pub fn trim_cache() {
    cache().lock().unwrap().images.truncate(cache_limit());
}
pub fn clear_requests() {
    cache().lock().unwrap().wanted.clear()
}
fn thumbnail_source(j: &Job) -> &str {
    if library::included(j) {
        &j.output
    } else {
        &j.path
    }
}
#[test]
#[ignore = "requires FFmpeg, run in isolation"]
fn preview_decode_smoke() {
    STATE.set(Default::default()).ok().unwrap();
    let file = std::env::temp_dir().join(format!("bw-motion-{}-{}.mkv", std::process::id(), now()));
    assert!(Command::new(exe(0))
        .args([
            "-v",
            "error",
            "-n",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=24:duration=4",
            "-c:v",
            "ffv1",
            "-threads",
            "1"
        ])
        .arg(&file)
        .status()
        .unwrap()
        .success());
    *PREVIEW.lock().unwrap() = Some(Preview::new(
        file.to_string_lossy().into_owned(),
        0.,
        Some(0),
    ));
    assert!(preview_request().is_none());
    let worker = thread::spawn(previews);
    for seek in [false, true] {
        for _ in 0..100 {
            thread::sleep(Duration::from_millis(60));
            let slot = PREVIEW.lock().unwrap();
            let p = slot.as_ref().unwrap();
            if p.complete && !p.pending && p.started >= p.token {
                break;
            }
        }
        let mut slot = PREVIEW.lock().unwrap();
        let p = slot.as_mut().unwrap();
        if !seek {
            assert_eq!(p.frames.len(), FRAME_COUNT * FRAME_BYTES);
            assert_ne!(p.frame(Duration::ZERO), p.frame(Duration::from_secs(1)));
            p.motion(75, 101);
        } else {
            assert!(
                p.seconds > 3.9
                    && p.frames.len() / FRAME_BYTES < 26
                    && p.frames.len() / FRAME_BYTES >= 19
            );
        }
    }
    EXIT.store(true, SeqCst);
    wake_preview();
    worker.join().unwrap();
    std::fs::remove_file(file).unwrap();
}
const FRAME_BYTES: usize = 256 * 144 * 3;
const PREVIEW_TIMER: usize = 7;
const FRAME_MS: u64 = 50;
const FRAME_COUNT: usize = 60;
struct Preview {
    path: String,
    seconds: f64,
    anchor: Option<i32>,
    cursor: Option<f64>,
    pending: bool,
    token: Instant,
    started: Instant,
    frames: Vec<u8>,
    complete: bool,
}
impl Preview {
    fn new(path: String, seconds: f64, anchor: Option<i32>) -> Self {
        let now = Instant::now();
        Self {
            path,
            seconds,
            anchor,
            cursor: None,
            pending: true,
            token: now,
            started: now,
            frames: vec![],
            complete: false,
        }
    }
    fn motion(&mut self, x: i32, width: i32) {
        if (x - *self.anchor.get_or_insert(x)).abs() < if self.cursor.is_none() { 5 } else { 2 } {
            return;
        }
        self.anchor = Some(x);
        self.cursor = Some(x as f64 / (width - 1).max(1) as f64);
        self.pending = true;
        wake_preview();
    }
    fn frame(&self, elapsed: Duration) -> Option<&[u8]> {
        let n = self.frames.len() / FRAME_BYTES;
        if n == 0 {
            return None;
        }
        let tick = elapsed.as_millis() as usize / FRAME_MS as usize;
        let offset = if self.complete {
            tick % n
        } else {
            tick.min(n - 1)
        } * FRAME_BYTES;
        Some(&self.frames[offset..offset + FRAME_BYTES])
    }
}
static PREVIEW: Mutex<Option<Preview>> = Mutex::new(None);
unsafe fn target_preview(h: HWND, id: i32, mx: i32, my: i32) {
    let index = match (PAGE, id) {
        (2, 113) => state().lock().unwrap().active.map_or(-1, |i| i as i32),
        (2, 30000..=999999) => id - 30000,
        (10, 1000000..=1999999) => id - 1000000,
        _ => -1,
    };
    let source = if index >= 0 && !DRAG && !blocked() && !HIGH_RAM.load(SeqCst) {
        let s = state().lock().unwrap();
        s.d.jobs
            .get(index as usize)
            .map(|j| (thumbnail_source(j).to_owned(), j.seconds))
    } else {
        None
    };
    let area = HITS.with(|items| items.borrow().iter().find(|v| v.4 == id).copied());
    let pos = area.and_then(|(x, y, r, _, _)| {
        let (left, top, w, height) = if LIST {
            (x + 6, y + 4, 66, 37)
        } else {
            (x + 7, y + 7, r - x - 14, 130)
        };
        (mx >= left && mx < left + w && my >= top && my < top + height).then_some((mx - left, w))
    });
    let mut slot = PREVIEW.lock().unwrap();
    if slot.as_ref().map(|p| &p.path) == source.as_ref().map(|s| &s.0) {
        if let (Some(p), Some((x, w))) = (slot.as_mut(), pos) {
            p.motion(x, w)
        }
        return;
    }
    KillTimer(h, PREVIEW_TIMER);
    *slot = source.map(|(path, seconds)| {
        SetTimer(h, PREVIEW_TIMER, FRAME_MS as u32, None);
        wake_preview();
        Preview::new(path, seconds, pos.map(|v| v.0))
    });
    InvalidateRect(h, null(), 0);
}
fn preview_request() -> Option<(String, Instant, Option<f64>, f64)> {
    let mut slot = PREVIEW.lock().unwrap();
    let p = slot.as_mut()?;
    if !p.pending
        || p.token.elapsed() < Duration::from_millis(if p.cursor.is_some() { 145 } else { 75 })
    {
        return None;
    }
    p.pending = false;
    p.token = Instant::now();
    Some((p.path.clone(), p.token, p.cursor, p.seconds))
}
fn cancelled(token: Instant) -> bool {
    if EXIT.load(SeqCst) || blocked() || HIGH_RAM.load(SeqCst) {
        return true;
    }
    let slot = PREVIEW.lock().unwrap();
    !slot.as_ref().is_some_and(|p| {
        p.token == token
            && !(p.pending
                && token.elapsed() >= Duration::from_millis(145)
                && (p.started >= token || token.elapsed() > Duration::from_millis(480)))
    })
}
// Use a private child handle so a seek can never interrupt the conversion PID.
fn run_preview(cmd:Command,token:Instant,read:impl FnOnce(std::process::ChildStdout)+Send+'static) {
    run_decode(cmd,token,||cancelled(token),read)
}
pub fn run_decode(
    mut cmd: Command,
    token: Instant,
    stale: impl Fn()->bool,
    read: impl FnOnce(std::process::ChildStdout) + Send + 'static,
) {
    let Ok(mut child) = cmd
        .creation_flags(CREATE_NO_WINDOW | IDLE_PRIORITY_CLASS)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
    else {
        return;
    };
    let pipe = child.stdout.take().unwrap();
    let reader = thread::spawn(move || read(pipe));
    while !matches!(child.try_wait(), Ok(Some(_))) {
        if stale() || token.elapsed() > Duration::from_secs(8) {
            let _ = child.kill();
            let _ = child.wait();
            break;
        }
        thread::sleep(Duration::from_millis(16));
    }
    let _ = reader.join();
}
fn seek_time(fraction: f64, seconds: f64) -> f64 {
    (fraction.clamp(0., 1.) * (seconds - 0.12).max(0.)).max(0.)
}
static PREVIEW_WORKER: OnceLock<thread::Thread> = OnceLock::new();
fn wake_preview() {
    if let Some(worker) = PREVIEW_WORKER.get() {
        worker.unpark();
    }
}
pub fn previews() {
    let _ = PREVIEW_WORKER.set(thread::current());
    while !EXIT.load(SeqCst) {
        let Some((path, token, cursor, mut seconds)) = preview_request() else {
            let pending = PREVIEW.lock().unwrap().as_ref().is_some_and(|p| p.pending);
            thread::park_timeout(Duration::from_millis(if pending { 20 } else { 1000 }));
            continue;
        };
        if cancelled(token) {
            continue;
        }
        if cursor.is_some() && seconds <= 0. {
            let mut cmd = Command::new(exe(1));
            cmd.args([
                "-v",
                "error",
                "-show_entries",
                "format=duration",
                "-of",
                "csv=p=0",
                &path,
            ]);
            run_preview(cmd, token, move |pipe| {
                let mut value = String::new();
                let _ = pipe.take(128).read_to_string(&mut value);
                if let Some(p) = PREVIEW
                    .lock()
                    .unwrap()
                    .as_mut()
                    .filter(|p| p.token == token)
                {
                    p.seconds = value.trim().parse().unwrap_or(0.);
                }
            });
            if cancelled(token) {
                continue;
            }
            seconds = PREVIEW.lock().unwrap().as_ref().map_or(0., |p| p.seconds);
        }
        let pos = seek_time(cursor.unwrap_or(0.), seconds);
        let mut cmd = Command::new(exe(0));
        cmd.args([
            "-nostdin",
            "-v",
            "error",
            "-threads",
            "1",
            "-filter_threads",
            "1",
            "-ss",
            &format!("{pos:.3}"),
            "-i",
            &path,
            "-an",
            "-sn",
            "-frames:v",
            &FRAME_COUNT.to_string(),
            "-vf",
            "fps=20,scale=256:144:force_original_aspect_ratio=increase,crop=256:144,format=bgr24",
            "-threads",
            "1",
            "-f",
            "rawvideo",
            "pipe:1",
        ]);
        run_preview(cmd, token, move |mut pipe| {
            let mut frame = vec![0; FRAME_BYTES];
            for i in 0..FRAME_COUNT {
                if pipe.read_exact(&mut frame).is_err() {
                    break;
                }
                let mut slot = PREVIEW.lock().unwrap();
                let Some(p) = slot.as_mut().filter(|p| p.token == token) else {
                    break;
                };
                if i == 0 {
                    p.frames.clear();
                    p.started = Instant::now();
                    p.complete = false;
                }
                p.frames.extend_from_slice(&frame);
            }
        });
        if let Some(p) = PREVIEW
            .lock()
            .unwrap()
            .as_mut()
            .filter(|p| p.token == token)
        {
            p.complete = true;
        }
    }
}
#[test]
fn preview_scrubbing() {
    let mut p = Preview::new(String::new(), 60., Some(20));
    p.motion(22, 101);
    assert_eq!(p.cursor, None);
    p.motion(50, 101);
    assert_eq!(p.cursor, Some(0.5));
    p.motion(0, 101);
    assert_eq!(p.cursor, Some(0.));
    assert_eq!(seek_time(1., 60.), 59.88);
    p.frames = vec![0; FRAME_BYTES];
    p.frames.resize(2 * FRAME_BYTES, 1);
    assert_eq!(p.frame(Duration::from_millis(100)).unwrap()[0], 1);
    p.complete = true;
    assert_eq!(p.frame(Duration::from_millis(100)).unwrap()[0], 0);
}
pub fn fetch() {
    while !EXIT.load(SeqCst) {
        thread::sleep(Duration::from_millis(130));
        if blocked() || HIGH_RAM.load(SeqCst) {
            continue;
        }
        let item = {
            let mut t = cache().lock().unwrap();
            t.wanted.pop()
        };
        let Some((k, p, sec)) = item else { continue };
        let pos = if sec == 0 {
            "0.2".to_owned()
        } else {
            sec.to_string()
        };
        let large = k.ends_with("@large");
        let mut cmd = Command::new(exe(0));
        cmd.creation_flags(CREATE_NO_WINDOW | IDLE_PRIORITY_CLASS)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(Stdio::piped())
            .args([
                "-nostdin",
                "-v",
                "error",
                "-threads",
                "1",
                "-filter_threads",
                "1",
                "-ss",
                &pos,
                "-i",
                &p,
                "-an",
                "-sn",
                "-frames:v",
                "1",
                "-vf",
                if large {
                    "scale=960:540:force_original_aspect_ratio=increase,crop=960:540,format=bgr24"
                } else {
                    "scale=384:216:force_original_aspect_ratio=increase,crop=384:216,format=bgr24"
                },
                "-threads",
                "1",
                "-f",
                "rawvideo",
                "pipe:1",
            ]);
        let mut pixels = vec![];
        if let Ok(mut child) = cmd.spawn() {
            let pipe = child.stdout.take().unwrap();
            let read = thread::spawn(move || {
                let mut v = vec![];
                let _ = pipe.take(960 * 540 * 3 + 1).read_to_end(&mut v);
                v
            });
            let start = Instant::now();
            loop {
                if child.try_wait().ok().flatten().is_some() {
                    break;
                }
                if blocked() || EXIT.load(SeqCst) || start.elapsed().as_secs() > 6 {
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                thread::sleep(Duration::from_millis(65))
            }
            pixels = read.join().unwrap_or_default();
        }
        if blocked() || HIGH_RAM.load(SeqCst) {
            continue;
        }
        let mut t = cache().lock().unwrap();
        t.wanted.retain(|i| i.0 != k);
        if large {
            t.images.retain(|(key, _)| !key.ends_with("@large"));
        }
        t.images.push_front((k, pixels));
        t.images.truncate(cache_limit());
    }
}
pub unsafe fn picture(c: &Canvas, j: &Job, x: i32, y: i32, width: i32, height: i32, sec: u32) {
    let key = format!(
        "{}@{}{}",
        j.key,
        sec,
        if width > 450 { "@large" } else { "" }
    );
    let mut t = cache().lock().unwrap();
    let exact = t.images.iter().position(|(k, _)| k == &key);
    if !HIGH_RAM.load(SeqCst) && exact.is_none() && !t.wanted.iter().any(|v| v.0 == key) {
        t.wanted
            .insert(0, (key, thumbnail_source(j).to_owned(), sec))
    }
    let cached = exact.or_else(|| {
        t.images
            .iter()
            .position(|(k, v)| k.starts_with(&j.key) && !v.is_empty())
    });
    let slot = PREVIEW.lock().unwrap();
    let active = slot
        .as_ref()
        .filter(|p| matches!(PAGE, 2 | 10) && p.path == thumbnail_source(j));
    let frame = active.and_then(|p| p.frame(p.started.elapsed()));
    if let Some(pixels) = frame.or_else(|| cached.map(|i| t.images[i].1.as_slice())) {
        let (iw, ih) = if frame.is_some() {
            (256, 144)
        } else if pixels.len() == 960 * 540 * 3 {
            (960, 540)
        } else {
            (384, 216)
        };
        if pixels.len() == (iw * ih * 3) as usize {
            let mut bi: BITMAPINFO = zeroed();
            bi.bmiHeader.biSize = 40;
            bi.bmiHeader.biWidth = iw;
            bi.bmiHeader.biHeight = -ih;
            bi.bmiHeader.biPlanes = 1;
            bi.bmiHeader.biBitCount = 24;
            let reg = CreateRoundRectRgn(x, y, x + width + 1, y + height + 1, 14, 14);
            let saved = SaveDC(c.dc);
            clip_round(c.dc, reg);
            SetStretchBltMode(c.dc, HALFTONE as i32);
            let crop = (ih * width / height).min(iw);
            let ch = (iw * height / width).min(ih);
            StretchDIBits(
                c.dc,
                x,
                y,
                width,
                height,
                (iw - crop) / 2,
                (ih - ch) / 2,
                crop,
                ch,
                pixels.as_ptr() as _,
                &bi,
                DIB_RGB_COLORS,
                SRCCOPY,
            );
            RestoreDC(c.dc, saved);
            DeleteObject(reg);
            if let Some(p) = active {
                if let Some(f) = p.cursor {
                    let mark = (f * (width - 8) as f64).round() as i32;
                    c.rect(x + 4, y + height - 6, width - 8, 3, 0x142335, 2);
                    c.rect(x + 4, y + height - 6, mark.max(1), 3, MINT, 2);
                    if width > 120 && p.seconds > 0. {
                        c.rect(x + width - 63, y + height - 35, 56, 24, 0x142335, 7);
                        c.text(
                            x + width - 58,
                            y + height - 33,
                            50,
                            12,
                            FG,
                            &stamp(seek_time(f, p.seconds)),
                            true,
                        );
                    }
                }
            }
            return;
        }
    }
    c.rect(x, y, width, height, 0x1b3143, 13);
    c.text(
        x + width / 2 - 8,
        y + height / 2 - 14,
        24,
        17,
        DIM,
        "▶",
        false,
    )
}
pub unsafe fn gradient(dc: HDC, x: i32, y: i32, a: i32, b: i32, left: u32, right: u32, vert: bool) {
    let pt = |x, y, col: u32| TRIVERTEX {
        x,
        y,
        Red: ((col >> 16 & 255) * 257) as u16,
        Green: ((col >> 8 & 255) * 257) as u16,
        Blue: ((col & 255) * 257) as u16,
        Alpha: 65535,
    };
    let vertices = [pt(x, y, left), pt(x + a, y + b, right)];
    let m = [0u32, 1];
    GdiGradientFill(
        dc,
        vertices.as_ptr(),
        2,
        m.as_ptr() as _,
        1,
        if vert {
            GRADIENT_FILL_RECT_V
        } else {
            GRADIENT_FILL_RECT_H
        },
    );
}
// SelectClipRgn takes device coordinates while FrameRgn takes logical ones.
unsafe fn clip_round(dc: HDC, reg: HRGN) {
    let mut rect: RECT = zeroed();
    GetRgnBox(reg, &mut rect);
    let mut p = [
        POINT {
            x: rect.left,
            y: rect.top,
        },
        POINT {
            x: rect.right,
            y: rect.bottom,
        },
        POINT { x: 0, y: 0 },
        POINT { x: 14, y: 14 },
    ];
    LPtoDP(dc, p.as_mut_ptr(), 4);
    let clip = CreateRoundRectRgn(
        p[0].x,
        p[0].y,
        p[1].x + 1,
        p[1].y + 1,
        p[3].x - p[2].x,
        p[3].y - p[2].y,
    );
    ExtSelectClipRgn(dc, clip, RGN_AND);
    DeleteObject(clip);
}
unsafe fn outline(dc: HDC, reg: HRGN, color: u32) {
    let brush = CreateSolidBrush(rgb(color));
    FrameRgn(dc, reg, brush, 1, 1);
    DeleteObject(brush);
}
// Draw antialiased panels in physical pixels, preserving the current clip region.
unsafe fn smooth_panel(dc: HDC, x: i32, y: i32, a: i32, b: i32, r: i32, colors: [u32; 3]) -> bool {
    use windows_sys::Win32::Graphics::GdiPlus as gp;
    static INIT: OnceLock<usize> = OnceLock::new();
    if *INIT.get_or_init(|| {
        let mut token = 0;
        let mut input: gp::GdiplusStartupInput = zeroed();
        input.GdiplusVersion = 1;
        input.SuppressExternalCodecs = 1;
        gp::GdiplusStartup(&mut token, &input, null_mut());
        token
    }) == 0
    {
        return false;
    }
    let mut pts = [
        POINT { x, y },
        POINT { x: x + a, y: y + b },
        POINT { x: x + r, y: y + r },
    ];
    LPtoDP(dc, pts.as_mut_ptr(), 3);
    let saved = SaveDC(dc);
    if saved == 0 {
        return false;
    }
    SetMapMode(dc, MM_TEXT);
    SetViewportOrgEx(dc, 0, 0, null_mut());
    let (l, t, right, bottom) = (pts[0].x, pts[0].y, pts[1].x, pts[1].y);
    let d = (pts[2].x - l).min(right - l).min(bottom - t).max(1);
    let mut gfx = null_mut();
    let mut path = null_mut();
    let mut brush = null_mut();
    let mut pen = null_mut();
    let [top, base, edge] = colors.map(|v| v | 0xff000000);
    let ok = (|| {
        if gp::GdipCreateFromHDC(dc, &mut gfx) != 0 || gp::GdipCreatePath(0, &mut path) != 0 {
            return false;
        }
        gp::GdipSetSmoothingMode(gfx, gp::SmoothingModeAntiAlias);
        for (xx, yy, angle) in [
            (l, t, 180.),
            (right - d, t, 270.),
            (right - d, bottom - d, 0.),
            (l, bottom - d, 90.),
        ] {
            gp::GdipAddPathArcI(path, xx, yy, d, d, angle, 90.);
        }
        gp::GdipClosePathFigure(path);
        gp::GdipCreateLineBrushI(
            &gp::Point { X: l, Y: t },
            &gp::Point { X: l, Y: bottom },
            top,
            base,
            gp::WrapModeTileFlipY,
            &mut brush,
        ) == 0
            && gp::GdipCreatePen1(
                edge,
                ((right - l) as f32 / a as f32 * 0.8).max(1.),
                gp::UnitPixel,
                &mut pen,
            ) == 0
            && gp::GdipFillPath(gfx, brush.cast(), path) == 0
            && gp::GdipDrawPath(gfx, pen, path) == 0
    })();
    if !pen.is_null() {
        gp::GdipDeletePen(pen);
    }
    if !brush.is_null() {
        gp::GdipDeleteBrush(brush.cast());
    }
    if !path.is_null() {
        gp::GdipDeletePath(path);
    }
    if !gfx.is_null() {
        gp::GdipDeleteGraphics(gfx);
    }
    RestoreDC(dc, saved);
    ok
}
pub unsafe fn glass(dc: HDC, x: i32, y: i32, a: i32, b: i32, r: i32, col: u32) {
    glass_at(dc, x, y, a, b, r, col, 0.);
}
pub unsafe fn glass_at(dc: HDC, x: i32, y: i32, a: i32, b: i32, r: i32, col: u32, hover: f64) {
    let (top, base, edge) = match col {
        PANEL => (0x233246, 0x131e2e, 0x3a4d61),
        LINE => (0x374a61, 0x202f43, 0x52687e),
        MINT => (0x98ffde, 0x4adab7, 0xc5ffef),
        _ => (0x205051, 0x103035, 0x357570),
    };
    let top = blend(
        top,
        if col == MINT { 0xd6fff3 } else { 0x527990 },
        hover * 0.70,
    );
    let base = blend(
        base,
        if col == MINT { 0x74f8d7 } else { 0x26516a },
        hover * 0.7,
    );
    let edge = blend(edge, if col == MINT { 0xffffff } else { 0x8ce9da }, hover);
    if smooth_panel(dc, x, y, a, b, r, [top, base, edge]) {
        return;
    }
    let reg = CreateRoundRectRgn(x, y, x + a + 1, y + b + 1, r, r);
    let old = SaveDC(dc);
    clip_round(dc, reg);
    gradient(dc, x, y, a, b, top, base, true);
    outline(dc, reg, edge);
    gradient(
        dc,
        x + r / 2,
        y,
        a - r,
        1,
        if col == MINT { 0xe1ffff } else { 0x70899b },
        edge,
        false,
    );
    RestoreDC(dc, old);
    DeleteObject(reg);
}
pub static mut HOVER: i32 = -1;
pub static mut DRAG: bool = false;
pub static mut LIST: bool = false;
pub static mut TOP: i32 = 0;
pub static mut MAX: i32 = 0;
pub static mut SPAN: i32 = 438;
pub static mut THUMB: i32 = 0;
pub static mut SETTINGS: bool = false;
pub unsafe fn lookup(x: i32, y: i32) -> i32 {
    HITS.with(|m| {
        m.borrow()
            .iter()
            .rev()
            .find(|&&(l, t, r, b, _)| x >= l && x < r && y >= t && y < b)
            .map_or(-1, |v| v.4)
    })
}
pub const HOVER_TIMER: usize = 6;
#[derive(Default)]
struct HoverMotion {
    items: Vec<(i32, Slide)>,
    current: Option<i32>,
}
impl HoverMotion {
    fn at(slide: Slide, now: Instant) -> f64 {
        slide.at(now.saturating_duration_since(slide.start).as_secs_f64() * 1.25)
    }
    fn target(&mut self, next: Option<i32>, now: Instant, animate: bool) {
        if next == self.current {
            return;
        }
        self.current = next;
        if !animate {
            self.items.clear();
        }
        for (id, slide) in &mut self.items {
            let goal = if Some(*id) == next { 1. } else { 0. };
            if slide.to != goal {
                *slide = Slide {
                    start: now,
                    from: Self::at(*slide, now),
                    to: goal,
                };
            }
        }
        if let Some(id) = next {
            if !self.items.iter().any(|a| a.0 == id) {
                self.items.push((
                    id,
                    Slide {
                        start: now,
                        from: if animate { 0. } else { 1. },
                        to: 1.,
                    },
                ));
            }
        }
    }
    fn sample(&mut self, now: Instant) -> bool {
        self.items
            .retain(|(_, s)| s.to > 0. || Self::at(*s, now) > 0.);
        self.items.iter().any(|(_, s)| Self::at(*s, now) != s.to)
    }
}
thread_local! {
    static MOTION:std::cell::RefCell<HoverMotion>=Default::default();
    static LEVELS:std::cell::RefCell<Vec<(i32,f64)>>=Default::default();
    static BUTTONS:std::cell::RefCell<Vec<i32>>=Default::default();
}
pub fn amount(id: i32) -> f64 {
    LEVELS.with(|items| {
        items
            .borrow()
            .iter()
            .find(|v| v.0 == id)
            .map_or(0., |v| v.1)
    })
}
pub unsafe fn begin_hover(h: HWND) {
    BUTTONS.with(|b| b.borrow_mut().clear());
    MOTION.with(|m| {
        let mut m = m.borrow_mut();
        let now = Instant::now();
        if !m.sample(now) {
            KillTimer(h, HOVER_TIMER);
        }
        LEVELS.with(|items| {
            let mut items = items.borrow_mut();
            items.clear();
            items.extend(
                m.items
                    .iter()
                    .map(|(id, s)| (*id, HoverMotion::at(*s, now))),
            );
        });
    });
}
pub unsafe fn clear_hover(h: HWND) {
    target_preview(h, -1, 0, 0);
    KillTimer(h, HOVER_TIMER);
    HOVER = -1;
    MOTION.with(|m| *m.borrow_mut() = HoverMotion::default());
}
pub unsafe fn button_motion(dc: HDC, id: i32) -> (i32, f64) {
    BUTTONS.with(|b| b.borrow_mut().push(id));
    let level = amount(id);
    if level <= 0. {
        return (0, 0.);
    }
    let old = SaveDC(dc);
    if old != 0 {
        let mut scale: SIZE = zeroed();
        GetViewportExtEx(dc, &mut scale);
        let rise = (level * 3. * scale.cy as f64 / 690.).round() as i32;
        OffsetViewportOrgEx(dc, 0, -rise, null_mut());
    }
    (old, level)
}
pub unsafe fn lift(c: &Canvas, h: HWND) {
    let mut pt = POINT { x: 0, y: 0 };
    GetCursorPos(&mut pt);
    let here = WindowFromPoint(pt) == h;
    ScreenToClient(h, &mut pt);
    (pt.x, pt.y) = View::window(h).local(pt.x, pt.y);
    HOVER = if here && EDIT.is_null() {
        lookup(pt.x, pt.y)
    } else {
        -1
    };
    target_preview(h, HOVER, pt.x, pt.y);
    let next = if matches!(HOVER, -1 | 87 | 119 | 133) {
        None
    } else {
        Some(HOVER)
    };
    MOTION.with(|m| {
        let mut m = m.borrow_mut();
        if m.current != next {
            let mut enabled = 1i32;
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                (&mut enabled as *mut i32).cast(),
                0,
            );
            let animate = enabled != 0 && SetTimer(h, HOVER_TIMER, 15, None) != 0;
            m.target(next, Instant::now(), animate);
            if !animate {
                InvalidateRect(h, null(), 0);
            }
        }
    });
    // Other interactive tiles keep their own content and ease the outline in and out.
    LEVELS.with(|items| {
        for &(id, value) in items.borrow().iter() {
            if value <= 0.
                || matches!(id, 0..=9 | 118 | 140 | 143..=145 | 148)
                || BUTTONS.with(|b| b.borrow().contains(&id))
            {
                continue;
            }
            let hit = HITS.with(|v| v.borrow().iter().find(|v| v.4 == id).copied());
            if let Some((x, y, r, b, _)) = hit {
                if b - y < 25 {
                    continue;
                }
                let saved = SaveDC(c.dc);
                if matches!(PAGE, 2 | 10) && y > 145 && y < 154 + SPAN {
                    IntersectClipRect(c.dc, 230, 152, 1030 + View::window(h).extra, 154 + SPAN);
                }
                let rise = (3. * value).round() as i32;
                let reg = CreateRoundRectRgn(x, y - rise, r + 1, b + 1 - rise, 15, 15);
                clip_round(c.dc, reg);
                if rise > 0 {
                    BitBlt(c.dc, x, y - rise, r - x, b - y, c.dc, x, y, SRCCOPY);
                }
                outline(c.dc, reg, blend(0x344658, 0x8ce9da, value));
                RestoreDC(c.dc, saved);
                DeleteObject(reg);
            }
        }
    });
}
#[test]
fn hover_reverses_without_jumps() {
    let t = Instant::now();
    let mut m = HoverMotion::default();
    m.target(Some(12), t, true);
    let half = t + Duration::from_millis(80);
    m.target(Some(13), half, true);
    assert_eq!(m.items[0].1.from, 0.5);
    assert_eq!(m.items[1].1.from, 0.);
    let again = half + Duration::from_millis(80);
    m.target(Some(12), again, true);
    assert_eq!(m.items[0].1.from, 0.25);
    assert_eq!(m.items[1].1.from, 0.5);
    assert!(!m.sample(t + Duration::from_secs(1)));
    m.target(None, t + Duration::from_secs(1), true);
    assert!(!m.sample(t + Duration::from_secs(2)));
    assert!(m.items.is_empty());
    m.target(Some(12), t, false);
    assert!(!m.sample(t));
}

pub unsafe fn scroll(y: i32) {
    TOP = (((y - 154 - THUMB / 2) as f64 / (SPAN - THUMB).max(1) as f64) * MAX as f64)
        .round()
        .clamp(0., MAX as f64) as i32
}
unsafe fn review_stats(c:&Canvas,x:i32,y:i32,width:i32,stats:hud::Stats){
    c.rect(x,y,width,42,0x091725,9);
    for (i,(label,value)) in stats.columns().iter().enumerate(){
        let left=x+width*i as i32/4;
        let right=x+width*(i as i32+1)/4;
        if i>0 {c.rect(left,y+8,1,26,LINE,0);}
        for (offset,size,color,text) in [(1,14,if i==3{MINT}else{FG},value.as_str()),(21,12,DIM,*label)]{
            let font=ui_font(size,offset==1);
            let old=SelectObject(c.dc,font);
            SetTextColor(c.dc,rgb(color));
            let mut rect=RECT{left,top:y+offset,right,bottom:y+offset+19};
            DrawTextW(c.dc,w(text).as_mut_ptr(),-1,&mut rect,DT_CENTER|DT_SINGLELINE|DT_VCENTER|DT_NOPREFIX);
            SelectObject(c.dc,old);
            DeleteObject(font);
        }
    }
}
pub unsafe fn queue_page(c: &Canvas, s: &State, view: View) {
    let dx = view.extra;
    SPAN = 438 + view.tall;
    let end = 154 + SPAN;
    let library = PAGE == 10;
    let mode = if library { review::MODE.load(SeqCst) } else { 0 };
    if library && mode==0 && library::folders(c, &s.d, view) {
        return;
    }
    let bin=mode==4;
    let cfg = (mode!=0 && !bin).then(review::snapshot);
    let marks = (mode!=0 && !bin).then(||review::results().lock().unwrap());
    let mut scores = HashMap::new();
    let (mut total,mut done,mut failed)=(0,0,0);
    let mut v: Vec<_> =
        s.d.jobs
            .iter()
            .enumerate()
            .filter(|(idx, j)| {
                if bin {return recovery::visible(j)}
                if let (Some(cfg),Some(map))=(&cfg,&marks) {
                    if !library::included(j){return false}
                    let f=cfg.flags(&j.output);
                    if f==0{return false}
                    total+=1;
                    let Some(m)=map.get(&j.output) else{return false};
                    if m.reason=="Unavailable"{failed+=1;}else{done+=1;}
                    let points=m.points(f);
                    scores.insert(*idx,(points,f,m));
                    mode==1 || mode==2 && points>=45 || mode==3 && m.low(f)
                } else if library {
                    library::included(j) && library::selected(j)
                } else {
                    matches!(&*j.status, "Queued" | "Running")
                }
            })
            .collect();
    if bin {
        v.sort_by_key(|(_,j)|recovery::deadline(j));
    } else if mode!=0 {
        v.sort_by_key(|(idx,j)|std::cmp::Reverse((scores[idx].0,j.time)));
    } else if library {
        v.sort_by_key(|(_, j)| std::cmp::Reverse(j.time));
    } else {
        v.sort_by_key(|(_, j)| j.status != "Running");
    }
    let conversions=v.len();
    if !library {
        let reviews=review::queue(s);
        v.extend(reviews.iter().map(|&i|(i,&s.d.jobs[i])));
        if let Some(i)=s.reviewing {
            if let Some(pos)=v.iter().position(|(idx,_)|*idx==i) {v[..=pos].rotate_right(1);}
        }
    }
    let n = v.len();
    let count=format!("{conversions} convert  •  {} review",n-conversions);
    if library {
        c.button(238, 103, 119, "‹  Folders", false, 141);
        if bin {
            c.text(238,62,780+dx,15,DIM,"7-day bin   •   Clips stay on disk until permanent removal after seven days when idle.",false);
            c.button(367,103,146,"Clip Review",false,154);
            c.text(533,109,211+dx,14,MINT,&format!("{n} recoverable"),true);
        } else if mode!=0 {
            review::header(c,dx,mode,done,total,failed,review_held(s)||s.active.is_some());
        } else {
        c.button(367, 103, 158, "Recompress  ▾", false, 142);
        c.button(612 + dx,103,139,"Review ▾",false,159);
        c.text(
            540,
            108,
            70 + dx,
            15,
            MINT,
            &format!("{n} clips"),
            true,
        );
        }
    } else {
        c.button(238, 103, 143, "+  Add videos", true, 10);
        c.button(393, 103, 145, "Clear waiting", false, 18);
        if s.d.jobs.iter().any(waiting) {
            c.button(
                550,
                103,
                201,
                &format!(
                    "Speed  |  {}  ▾",
                    waiting_speed(&s.d).map(|i| SPEEDS[i]).unwrap_or("Mixed")
                ),
                false,
                149,
            );
            c.text(440, 32, 200, 14, DIM, &count, false);
        } else {
            c.text(555, 110, 180, 14, DIM, &count, false);
        }
    }
    c.button(763 + dx, 103, 90, "Top", false, 112);
    if !bin {
        c.button(865 + dx, 103, 76, "Grid", !LIST, 110);
        c.button(950 + dx, 103, 74, "List", LIST, 111);
    }
    let columns = if LIST || bin { 1 } else { (774 + dx) / 258 };
    let stride = (774 + dx) / columns;
    let pitch = if bin {76} else if LIST { 55 } else { 219 };
    let rows = (n as i32 + columns - 1) / columns;
    MAX = (rows * pitch - SPAN).max(0);
    TOP = TOP.clamp(0, MAX);
    if n == 0 {
        c.text(
            252,
            188,
            690,
            20,
            DIM,
            if bin {"The 7-day bin is empty."} else if mode!=0 {
                if total==0 {"Use Settings to enable review for your library."}else{"No matching clips yet. Review runs when idle."}
            } else if library {
                "Completed video conversions will appear here."
            } else {
                "No waiting jobs. Add videos to begin."
            },
            false,
        );
        return;
    }
    let dc = SaveDC(c.dc);
    IntersectClipRect(c.dc, 230, 154, 1010 + dx, end);
    for (i, (idx, j)) in v.iter().enumerate() {
        let y = 156 + (i as i32 / columns) * pitch - TOP;
        if y >= end || y + pitch <= 154 {
            continue;
        }
        let x = 238 + (i as i32 % columns) * stride;
        let width = stride - 12;
        let height = pitch - 10;
        let mut item;
        if bin {
            c.rect(x,y,width,height,PANEL,14);
            c.text(x+14,y+6,width-155,15,FG,&name(&j.output),true);
            c.text(x+14,y+33,width-155,13,DIM,&recovery::remaining(j),false);
            if y>=154 && y+height<=end {
                c.button(x+width-122,y+13,110,"Restore",true,11_000_000+*idx as i32);
            }
            continue;
        }
        let review_job = !library && library::included(j);
        let scanning = review_job && s.reviewing == Some(*idx);
        let detail = if scanning {s.stage.as_str()} else if s.d.review_busy_cpu {"Waiting for review"} else {"Waiting for idle review"};
        let j = if library || review_job {
            item = (**j).clone();
            item.path = item.output.clone();
            item.key = format!("library:{}:{}", item.time, item.output);
            &item
        } else {
            *j
        };
        let active = scanning || j.status == "Running";
        let col = if active { 0x123337 } else { PANEL };
        c.rect(x, y, width, height, col, 20);
        let mut title = name(&j.path);
        if title.starts_with("Call-of-Duty__") {
            title = title
                .trim_start_matches("Call-of-Duty__")
                .replace(".mp4", "")
                .replace("__", "   ·   ")
        }
        let mark=scores.get(idx);
        let stats=mark.and_then(|(_,f,m)|m.stats(*f));
        let summary=mark.map(|(_,f,m)|m.label(*f)).unwrap_or_default();
        if let Some((_,f,m))=mark {if f&2!=0 && !m.title.is_empty(){title=m.title.clone();}}
        let status = if review_job {
            if scanning {"Analyzing".into()} else {"Review".into()}
        } else if library {
            format!("▶  {}", stamp(j.seconds))
        } else if active {
            let m = meter().lock().unwrap();
            if s.stage.starts_with("Encoding") {
                format!("{}%   {}", percent(&m), m.codec)
            } else if s.stage.contains("Verifying") || s.stage.contains("final") {
                "Verifying".into()
            } else {
                "Sampling".into()
            }
        } else {
            "Queued".into()
        };
        if LIST {
            picture(c, j, x + 6, y + 4, 66, 37, 0);
            c.text(
                x + 85,
                y + 10,
                if waiting(j) { 212 } else if mode!=0 || review_job {325} else { 431 } + dx,
                15,
                FG,
                &title,
                true,
            );
            if let Some(stats)=stats{
                review_stats(c,x+426+dx,y+1,245,stats);
            } else if mode!=0 {
                c.text(x+426+dx,y+11,245,13,MINT,&summary,false);
            } else if review_job {
                c.text(x+421+dx,y+11,211,13,MINT,detail,false);
            } else if !waiting(j) {
                c.text(
                    x + 532 + dx,
                    y + 11,
                    96,
                    13,
                    DIM,
                    if library {
                        &j.codec
                    } else {
                        CODECS[j.opt.codec]
                    },
                    false,
                );
            }
            c.text(
                x + 637 + dx,
                y + 10,
                119,
                14,
                if active { MINT } else { DIM },
                if mode!=0 {""}else{&status},
                true,
            );
        } else {
            picture(c, j, x + 7, y + 7, width - 14, 130, 0);
            c.rect(
                x + 15,
                y + 15,
                if active { 108 } else { 82 },
                26,
                if active { MINT } else { 0x101826 },
                15,
            );
            c.text(
                x + 25,
                y + 17,
                102,
                13,
                if active { BG } else { FG },
                &status,
                true,
            );
            if let Some(stats)=stats{
                review_stats(c,x+10,y+92,width-20,stats);
            }
            if active && !scanning {
                let m = meter().lock().unwrap();
                let end = percent(&m) * (width - 14) / 100;
                if end > 0 {
                    c.rect(x + 7, y + 133, end, 4, MINT, 3)
                }
            }
            c.text(x + 13, y + 143, width - 27, 15, FG, &title, true);
            if !waiting(j) {
                let label=lab::game_title(&j.path).unwrap_or(PROFILES[j.opt.profile]);
                let info = if review_job {detail.to_owned()} else if mode!=0 {summary} else if library {
                    format!("{}  •  {}  •  {}", label, j.codec, size(j.after))
                } else {
                    format!(
                        "{}   •   {}   •   {} bit",
                        label, CODECS[j.opt.codec], j.opt.depth
                    )
                };
                c.text(x + 13, y + 171, width - 27, 13, DIM, &info, false)
            }
        }
        let top = y.max(154);
        let bottom = (y + height).min(end);
        if bottom > top {
            hit(
                x,
                top,
                width,
                bottom - top,
                if library || review_job {
                    1_000_000 + *idx as i32
                } else if active {
                    113
                } else {
                    30000 + *idx as i32
                },
            );
            if mode!=0 {
                let bx=x+width-74;
                let by=y+if LIST {7}else{14};
                c.rect(bx,by,61,29,0x102639,12);
                c.text(bx+12,by+3,48,14,MINT,"Info",true);
                if (by+29).min(bottom)>by.max(top){
                    hit(bx,by.max(top),61,(by+29).min(bottom)-by.max(top),8_000_000+*idx as i32);
                }
            }
            if !library && waiting(j) {
                let dropdown = |a: i32, b: i32, w: i32, id: i32, label: &str| {
                    let t = b.max(top);
                    let h = (b + 28).min(bottom) - t;
                    if h <= 0 {
                        return;
                    }
                    let id = id + *idx as i32;
                    c.rect(
                        a,
                        b,
                        w,
                        28,
                        if HOVER == id { 0x39627a } else { 0x28445a },
                        10,
                    );
                    c.text(a + 8, b + 3, w - 24, 13, MINT, label, true);
                    c.text(a + w - 16, b + 3, 15, 13, MINT, "▾", true);
                    hit(a, t, w, h, id);
                };
                let codec = CODECS[codec_family(j.opt.codec)];
                if LIST {
                    dropdown(x + 300 + dx, y + 8, 141, 6_000_000, PROFILES[j.opt.profile]);
                    dropdown(x + 448 + dx, y + 8, 79, 7_000_000, codec);
                    dropdown(x + 534 + dx, y + 8, 95, 3_000_000, SPEEDS[j.opt.speed]);
                } else {
                    dropdown(
                        x + 10,
                        y + 168,
                        width - 119,
                        6_000_000,
                        PROFILES[j.opt.profile],
                    );
                    dropdown(
                        x + width - 134,
                        y + 14,
                        119,
                        7_000_000,
                        &format!("{} • {} bit", codec, j.opt.depth),
                    );
                    dropdown(x + width - 103, y + 168, 93, 3_000_000, SPEEDS[j.opt.speed]);
                }
            }
        }
    }
    RestoreDC(c.dc, dc);
    if MAX > 0 {
        THUMB = (SPAN * SPAN / (MAX + SPAN)).max(30);
        let start = 154 + TOP * (SPAN - THUMB) / MAX;
        c.rect(1016 + dx, 154, 6, SPAN, LINE, 6);
        c.rect(1015 + dx, start, 8, THUMB, 0x8cafbe, 8);
        hit(1007 + dx, 154, 25, SPAN, 119)
    }
}

// Freeze one forecast per encode. FFmpeg writes buffered chunks, so dividing
// bytes written by elapsed media time produces a misleading rising estimate.
fn forecast(j: &Job, history: &[Job]) -> Option<(u64, u64)> {
    if j.predicted == 0 {
        return None;
    }
    let mut ratios: Vec<_> = history
        .iter()
        .filter(|h| {
            done(h)
                && h.predicted > 0
                && h.after > 0
                && h.codec == j.codec
                && h.opt.profile == j.opt.profile
                && h.opt.speed == j.opt.speed
                && h.opt.depth == j.opt.depth
                && h.opt.audio == j.opt.audio
                && h.opt.crf == j.opt.crf
        })
        .collect();
    ratios.sort_unstable_by_key(|h| std::cmp::Reverse(h.time));
    let mut factors: Vec<_> = ratios
        .iter()
        .take(40)
        .map(|h| h.after as f64 / h.predicted as f64)
        .collect();
    factors.sort_unstable_by(f64::total_cmp);
    let n = factors.len();
    let (lo, hi) = if n >= 8 {
        let center = factors[n / 2];
        (
            (factors[n / 10] - 0.02).min(center * 0.92).max(0.01),
            (factors[n - 1 - n / 10] + 0.02).max(center * 1.08),
        )
    } else if j.opt.crf > 0 {
        (0.75, 1.25)
    } else {
        (0.90, 1.10)
    };
    Some((
        (j.predicted as f64 * lo).floor() as u64,
        (j.predicted as f64 * hi).ceil() as u64,
    ))
}
fn range_text((low, high): (u64, u64), src: u64) -> String {
    let (divisor, unit) = if high >= 1_000_000_000 {
        (1e9, "GB")
    } else if high >= 1_000_000 {
        (1e6, "MB")
    } else {
        (1e3, "KB")
    };
    let (lo, hi) = (low as f64 / divisor, high as f64 / divisor);
    let text = if lo < 10. {
        format!(
            "{:.1}–{:.1}",
            (lo * 10.).floor() / 10.,
            (hi * 10.).ceil() / 10.
        )
    } else {
        format!("{:.0}–{:.0}", lo.floor(), hi.ceil())
    };
    format!(
        "Est. final   {text} {unit}   •   {:.0}–{:.0}% of original",
        (low as f64 * 100. / src as f64).floor(),
        (high as f64 * 100. / src as f64).ceil()
    )
}
fn size_lines(m: &Meter, done: bool) -> (String, String) {
    if m.src == 0 {
        return ("Reading source size…".into(), String::new());
    }
    let actual = if m.bytes == 0 {
        format!("Original   {}", size(m.src))
    } else {
        format!(
            "{} of {}   •   {:.1}% of original",
            size(m.bytes),
            size(m.src),
            m.bytes as f64 * 100. / m.src as f64
        )
    };
    let estimate = if done {
        "Encoded size   •   checking quality".into()
    } else if let Some(bounds) = m.forecast {
        if m.bytes > bounds.1 {
            "Above estimated range   •   awaiting final size".into()
        } else {
            range_text(bounds, m.src)
        }
    } else {
        "Estimating final size…".into()
    };
    (actual, estimate)
}
#[test]
fn output_size_ratio() {
    let mut j = Job {
        predicted: 35_000_000,
        after: 34_000_000,
        status: "Saved".into(),
        ..Default::default()
    };
    let history = vec![j.clone(); 12];
    let mut m = Meter {
        src: 100_000_000,
        forecast: forecast(&j, &history),
        duration: 60.,
        ..Default::default()
    };
    let initial = size_lines(&m, false).1;
    assert!(initial.contains("31–37%"), "{initial}");
    for (time, bytes) in [(5., 1_500_000), (30., 15_000_000), (59., 34_000_000)] {
        m.bytes = bytes;
        m.time = time;
        assert_eq!(size_lines(&m, false).1, initial);
    }
    assert!(size_lines(&m, false).0.contains("34.0%"));
    m.bytes = 42_000_000;
    assert!(size_lines(&m, false).1.contains("Above"));
    assert!(size_lines(&m, true).1.contains("checking"));
    j.predicted = 0;
    assert!(forecast(&j, &history).is_none());
    m.src = 0;
    assert!(!size_lines(&m, false).0.contains('%'));
}
pub unsafe fn convert(c: &Canvas, s: &State, v: View) {
    let (dx, dy) = (v.extra, v.tall);
    let pw = (358 + dx).min((201 + dy) * 16 / 9 + 1);
    let ph = pw * 9 / 16;
    let padx = (358 + dx - pw) / 2;
    let pady = (201 + dy - ph) / 2;
    let offset = dy / 2;
    let m = meter().lock().unwrap().clone();
    let job = s.active.map(|i| &s.d.jobs[i]);
    let paused = PAUSE.load(SeqCst) || !s.hold.is_empty();
    let encoding = s.stage.starts_with("Encoding");
    let validating = s.stage.starts_with("Verifying") || s.stage.contains("final");
    let phase = if validating {
        2
    } else if encoding {
        1
    } else {
        0
    };
    let pct = percent(&m);
    c.rect(238, 104, 787 + dx, 342 + dy, PANEL, 26);
    if let Some(j) = job {
        let sec = if m.time > 0. {
            ((m.time.min((m.duration - 0.6).max(0.)) / 3.).floor() * 3.) as u32
        } else {
            0
        };
        picture(c, j, 253 + padx, 120 + pady, pw, ph, sec);
        c.rect(264 + padx, 131 + pady, 128, 28, 0x101826, 14);
        c.text(
            274 + padx,
            134 + pady,
            113,
            13,
            MINT,
            &format!("Source   {}", stamp(sec as f64)),
            true,
        );
        c.text(632 + dx, 119 + offset, 373, 18, FG, &name(&j.path), true);
        c.text(632 + dx, 152 + offset, 370, 14, DIM, &m.format, false);
        let title = if paused {
            "On hold".into()
        } else if encoding {
            format!("{pct}%")
        } else if validating {
            "Checking".into()
        } else {
            "Sampling".into()
        };
        c.text(629 + dx, 176 + offset, 365, 37, MINT, &title, true);
        c.text(632 + dx, 230 + offset, 372, 15, FG, &s.stage, true);
        let label = if encoding {
            format!(
                "{} / {}   •   {:.1} fps   •   {:.2}×   •   Frame {}",
                stamp(m.time),
                stamp(m.duration),
                m.fps,
                m.speed,
                m.frame
            )
        } else {
            profile(&j.opt)
        };
        c.text(632 + dx, 262 + offset, 371, 14, DIM, &label, false);
        let estimate_time = eta(s, &m, paused);
        c.text(632 + dx, 292 + offset, 380, 14, MINT, &estimate_time, true);
        let mut marks = vec![0; 52];
        let max = m.trail.iter().copied().fold(1f64, f64::max);
        for (i, &v) in m.trail.iter().rev().enumerate() {
            marks[51 - i] = (v / max * 22.) as i32
        }
        for (i, h) in marks.iter().enumerate() {
            c.rect(
                256 + (358 + dx) * i as i32 / 52,
                354 + dy - h,
                (358 + dx) / 52 - 2,
                h + 3,
                if *h > 0 { 0x66cebf } else { 0x42556a },
                3,
            )
        }
        let (actual, estimate) = size_lines(&m, validating);
        c.text(632 + dx, 318 + offset, 380, 15, FG, &actual, true);
        c.text(632 + dx, 343 + offset, 380, 14, DIM, &estimate, false);
        for (i, title) in ["Analyze", "Encode", "Verify"].iter().enumerate() {
            let x = 256 + i as i32 * (254 + dx / 3);
            c.rect(x, 379 + dy, 241 + dx / 3, 7, LINE, 6);
            let fill = if phase > i {
                241 + dx / 3
            } else if phase == i && i == 1 {
                (241 + dx / 3) * pct / 100
            } else {
                0
            };
            if fill > 0 {
                c.rect(x, 379 + dy, fill, 7, MINT, 6)
            }
            c.text(
                x,
                394 + dy,
                236,
                14,
                if i <= phase { MINT } else { DIM },
                &format!(
                    "{}  {}",
                    if i < phase {
                        "✓"
                    } else if i == phase {
                        "●"
                    } else {
                        "○"
                    },
                    title
                ),
                true,
            )
        }
    } else {
        if s.d.jobs.iter().any(|j| j.status == "Queued") {
            c.text(266, 165, 700, 26, MINT, &eta(s, &m, paused), true);
        } else {
            c.text(266, 165, 700, 26, FG, "Ready for your next recording", true);
        }
        c.text(
            266,
            218,
            700,
            16,
            DIM,
            "Add a clip or choose a folder. Live previews and encoder progress appear here.",
            false,
        );
        c.button(266, 274, 180, "Batch settings", false, 115)
    }
    let next = s.d.jobs.iter().find(|j| j.status == "Queued");
    c.text(240, 460 + dy, 100, 13, MINT, "UP NEXT", true);
    c.text(
        329,
        458 + dy,
        686,
        15,
        FG,
        &next
            .map(|j| name(&j.path))
            .unwrap_or("No waiting jobs".into()),
        false,
    );
    c.text(
        240,
        495 + dy,
        780,
        14,
        DIM,
        &format!("New jobs   /   {}", profile(&s.d.opt)),
        false,
    );
    c.button(238, 545 + dy, 144, "Add videos", true, 10);
    c.button(394, 545 + dy, 144, "Add folder", false, 11);
    c.button(550, 545 + dy, 152, "Job queue", false, 2);
    c.button(714, 545 + dy, 165, "Batch settings", false, 115);
}

fn nice(v: f64) -> f64 {
    if v <= 0. {
        return 1.;
    }
    let scale = 10f64.powf(v.log10().floor());
    [1., 1.25, 1.5, 2., 2.5, 3., 4., 5., 6., 8., 10.]
        .into_iter()
        .map(|n| n * scale)
        .find(|n| *n >= v)
        .unwrap_or(v)
}
fn tick(n: f64) -> String {
    if n == 0. {
        return "0".into();
    }
    format!("{n:.5}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .into()
}
pub fn blend(a: u32, b: u32, f: f64) -> u32 {
    let mut v = 0;
    for k in [0, 8, 16] {
        v |=
            ((((a >> k) & 255) as f64 * (1. - f) + ((b >> k) & 255) as f64 * f).round() as u32) << k
    }
    v
}
fn totals(d: &Data) -> Vec<(u64, u64)> {
    let mut jobs: Vec<_> = d.jobs.iter().filter(|j| done(j)).collect();
    jobs.sort_by_key(|j| j.time);
    let mut points = vec![(0, 0)];
    for j in jobs {
        let (a, b) = *points.last().unwrap();
        points.push((a + j.before, b + j.after))
    }
    points
}
pub unsafe fn chart(c: &Canvas, h: HWND, d: &Data) {
    const RED: u32 = 0xff666f;
    const BLUE: u32 = 0x519bff;
    let points = totals(d);
    let n = points.len() - 1;
    let (before, after) = points[n];
    let (extra,trimmed)=trim::totals(d);
    let saved=before.saturating_sub(after).saturating_add(trimmed);
    let v = View::window(h);
    let (dx, dy) = (v.extra, v.tall);
    let top = nice(before as f64 / 1e9 * 1.055);
    c.rect(238, 100, 385 + dx / 2, 83, 0x123337, 23);
    c.rect(635 + dx / 2, 100, 188 + dx / 4, 83, PANEL, 23);
    c.rect(
        835 + dx / 2 + dx / 4,
        100,
        190 + dx - dx / 2 - dx / 4,
        83,
        PANEL,
        23,
    );
    c.text(259, 104, 330, 13, MINT, "LIFETIME SIZE SAVINGS", true);
    c.text(257, 130, 235, 35, FG, &size(saved), true);
    if trimmed>0 {c.text(466,109,146+dx/2,13,MINT,&format!("Trims  +{}",size(trimmed)),true);}
    c.text(
        488,
        139,
        126,
        16,
        MINT,
        &format!("{:.1}% less", saved as f64 * 100. / before.saturating_add(extra).max(1) as f64),
        true,
    );
    c.text(651 + dx / 2, 104, 165, 13, DIM, "CONVERTED", true);
    c.text(651 + dx / 2, 131, 160, 31, FG, &n.to_string(), true);
    let secs: f64 = d.jobs.iter().filter(|x| done(x)).map(|x| x.seconds).sum();
    c.text(853 + dx / 2 + dx / 4, 104, 150, 13, DIM, "FOOTAGE", true);
    c.text(
        851 + dx / 2 + dx / 4,
        131,
        162,
        30,
        FG,
        &if secs >= 3600. {
            format!("{:.1} hr", secs / 3600.)
        } else {
            format!("{} min", (secs / 60.).round() as u64)
        },
        true,
    );
    c.rect(238, 279, 787 + dx, 231 + dy, PANEL, 24);
    c.text(257, 289, 231, 18, FG, "Conversion history", true);
    for (x, color, label, num) in [
        (508, RED, "Original", before),
        (747, BLUE, "Converted", after),
    ] {
        c.rect(x, 302, 19, 4, color, 4);
        c.text(
            x + 26,
            292,
            203,
            14,
            FG,
            &format!("{label}   {}", size(num)),
            true,
        )
    }
    let (l, t, width, height) = (317, 340, 671 + dx, 107 + dy);
    let bottom = t + height;
    // Rasterize at the physical viewport size. Hover changes only the overlay.
    let mut extent = [
        POINT { x: l, y: t },
        POINT {
            x: l + width,
            y: t + height,
        },
    ];
    LPtoDP(c.dc, extent.as_mut_ptr(), 2);
    let (pw, ph) = (
        (extent[1].x - extent[0].x).max(1),
        (extent[1].y - extent[0].y).max(1),
    );
    thread_local! {static GRAPH:std::cell::RefCell<(i32,i32,Vec<(u64,u64)>,Vec<u32>)>=Default::default();}
    GRAPH.with(|cache| {
        let mut entry = cache.borrow_mut();
        let (width, height) = (pw, ph);
        if entry.0 != pw || entry.1 != ph || entry.2 != points {
            let mut pixels = vec![0u32; ((width + 1) * (height + 1)) as usize];
            let coords = |x: f64| {
                let u = x * n as f64 / width as f64;
                let i = (u.floor() as usize).min(n);
                let j = (i + 1).min(n);
                let f = |a: u64, b: u64| {
                    height as f64 * (1. - (a as f64 + (b - a) as f64 * (u - i as f64)) / 1e9 / top)
                };
                (f(points[i].0, points[j].0), f(points[i].1, points[j].1))
            };
            for x in 0..=width {
                let (a, b) = coords(x as f64);
                for y in 0..=height {
                    let u = y as f64;
                    let mut color = blend(0x1c2b40, 0x152235, u / height as f64);
                    if u > a && u < b {
                        color = blend(0x452e44, 0x263c5d, (u - a) / (b - a))
                    }
                    if u >= b {
                        color = blend(color, 0x235cb4, 0.22 * (1. - (u - b) / height as f64))
                    }
                    if (y * 4 + 2) % height < 4 {
                        color = blend(color, 0xa0c4da, 0.16)
                    }
                    if n > 0 {
                        for (k, col) in [(a, RED), (b, BLUE)] {
                            color = blend(
                                color,
                                col,
                                (1.45 * height as f64 / (161 + dy) as f64 + 0.5 - (u - k).abs())
                                    .clamp(0., 1.),
                            )
                        }
                    }
                    pixels[(y * (width + 1) + x) as usize] = color;
                }
            }

            *entry = (pw, ph, points.clone(), pixels);
        }
        let pixels = &entry.3;
        let saved = SaveDC(c.dc);
        SetMapMode(c.dc, MM_TEXT);
        SetViewportOrgEx(c.dc, 0, 0, null_mut());
        let mut bi: BITMAPINFO = zeroed();
        bi.bmiHeader.biSize = 40;
        bi.bmiHeader.biWidth = width + 1;
        bi.bmiHeader.biHeight = -(height + 1);
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        StretchDIBits(
            c.dc,
            extent[0].x,
            extent[0].y,
            width + 1,
            height + 1,
            0,
            0,
            width + 1,
            height + 1,
            pixels.as_ptr() as _,
            &bi,
            DIB_RGB_COLORS,
            SRCCOPY,
        );

        RestoreDC(c.dc, saved);
    });
    c.text(258, 311, 54, 12, DIM, "GB", true);
    for i in 0..5 {
        c.text(
            258,
            t + height * i / 4 - 11,
            58,
            12,
            DIM,
            &tick(top * (4 - i) as f64 / 4.),
            false,
        )
    }
    let ticks = n.min(7);
    for i in 0..=ticks {
        let count = (i * n + ticks / 2) / ticks.max(1);
        let x = l + (count * width as usize / n.max(1)) as i32;
        c.text(
            x - 4 - (count.to_string().len() as i32 - 1) * 3,
            bottom + 2,
            61,
            12,
            DIM,
            &count.to_string(),
            false,
        )
    }
    c.text(
        594 + dx / 2,
        478 + dy,
        235,
        13,
        DIM,
        "Videos converted",
        true,
    );
    if n == 0 {
        c.text(
            432,
            349,
            537,
            16,
            FG,
            "Your first verified conversion will start both lines.",
            true,
        );
        return;
    }
    let mut pt: POINT = zeroed();
    GetCursorPos(&mut pt);
    ScreenToClient(h, &mut pt);
    (pt.x, pt.y) = View::window(h).local(pt.x, pt.y);
    let hovering = (l..=l + width).contains(&pt.x) && (t..=bottom).contains(&pt.y);
    let k = if hovering {
        ((pt.x - l) as f64 * n as f64 / width as f64).round() as usize
    } else {
        n
    };
    let x = l + (k as f64 * width as f64 / n as f64).round() as i32;
    if hovering {
        c.rect(x, t, 1, height, DIM, 0)
    }
    for (value, col) in [(points[k].0, RED), (points[k].1, BLUE)] {
        let y = bottom - (value as f64 / 1e9 / top * height as f64).round() as i32;
        c.rect(x - 6, y - 6, 12, 12, BG, 12);
        c.rect(x - 4, y - 4, 8, 8, col, 8)
    }
    if hovering {
        let tx = if x > 756 + dx { x - 222 } else { x + 12 };
        c.rect(tx, 328, 208, 128, PANEL, 17);
        c.text(tx + 13, 335, 183, 15, FG, &format!("{k} videos"), true);
        for (i, (label, val, col)) in [
            ("Original", points[k].0, RED),
            ("Converted", points[k].1, BLUE),
            ("Saved", points[k].0 - points[k].1, MINT),
        ]
        .iter()
        .enumerate()
        {
            c.text(
                tx + 13,
                364 + i as i32 * 27,
                183,
                14,
                *col,
                &format!("{label}   {}", size(*val)),
                true,
            )
        }
    }
}
#[test]
fn ordered_totals() {
    let mut d = Data::default();
    for (t, s, a, b) in [
        (2, "Replaced", 8, 6),
        (1, "Saved", 9, 5),
        (3, "Skipped", 9, 9),
    ] {
        d.jobs.push(Job {
            time: t,
            status: s.into(),
            before: a,
            after: b,
            ..Default::default()
        })
    }
    assert_eq!(totals(&d), vec![(0, 0), (9, 5), (17, 11)])
}
#[test]
fn progress_values() {
    reset();
    meter().lock().unwrap().duration = 80.;
    parse(&b"out_time_us=20000000\nspeed=1.5x\nframe=600\nprogress=continue\n"[..]);
    let m = meter().lock().unwrap();
    assert_eq!(percent(&m), 25);
    assert_eq!(m.frame, 600);
    assert_eq!(m.speed, 1.5)
}
