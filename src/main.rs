#![windows_subsystem = "windows"]
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs,
    io::{Read, Write},
    mem::zeroed,
    os::windows::{fs::MetadataExt, io::AsRawHandle, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    ptr::{null, null_mut},
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering::*},
        Arc, Mutex, OnceLock,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    Storage::FileSystem::*,
    System::{
        Com::*, Diagnostics::ToolHelp::*, LibraryLoader::*, Performance::*, Power::*, Threading::*,
    },
    UI::{Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
};
type R<T> = Result<T, Box<dyn std::error::Error>>;
fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn str16(a: &[u16]) -> String {
    String::from_utf16_lossy(a.split(|x| *x == 0).next().unwrap())
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn size(n: u64) -> String {
    let mut x = n as f64;
    for u in ["B", "KB", "MB", "GB", "TB", "PB"] {
        if x < 1000. {
            return format!("{x:.2} {u}");
        }
        x /= 1000.;
    }
    format!("{n} B")
}
fn name(p: &str) -> String {
    Path::new(p)
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into()
}
fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("BitWise Video")
}
fn key(p: &str) -> R<String> {
    let m = fs::symlink_metadata(p)?;
    if m.file_attributes() & 1024 != 0 || !m.is_file() {
        return Err("Not a regular local file".into());
    }
    Ok(format!(
        "{}|{}|{}",
        p.to_lowercase(),
        m.len(),
        m.last_write_time()
    ))
}
fn hash(p: &str) -> R<String> {
    let mut h = Sha256::new();
    std::io::copy(&mut fs::File::open(p)?, &mut h)?;
    Ok(format!("{:x}", h.finalize()))
}
const PROFILES: [&str; 12] = [
    "Balanced",
    "Gameplay",
    "Competitive FPS",
    "High quality",
    "Storage saver",
    "Archive",
    "Custom",
    "Gaming archive",
    "Cinematic games",
    "Livestream",
    "Screen capture",
    "Camera",
];
const CODECS: [&str; 9] = [
    "Smart",
    "AV1",
    "H.265",
    "HEVC NVENC",
    "AV1 NVENC",
    "HEVC QSV",
    "AV1 QSV",
    "HEVC AMF",
    "AV1 AMF",
];
const ENCODERS: [&str; 9] = [
    "",
    "libsvtav1",
    "libx265",
    "hevc_nvenc",
    "av1_nvenc",
    "hevc_qsv",
    "av1_qsv",
    "hevc_amf",
    "av1_amf",
];
fn av1_mode(c: usize) -> bool {
    matches!(c, 1 | 4 | 6 | 8)
}
fn hardware_bit(c: usize, depth: u32) -> u32 {
    1u32 << (c + if depth == 10 { 10 } else { 0 })
}
fn next_encoder(now: usize, depth: u32, mask: u32, crf: u32) -> usize {
    for n in 1..=CODECS.len() {
        let c = (now + n) % CODECS.len();
        if c <= 2 || ((mask & hardware_bit(c, depth) != 0) && (c <= 4 || crf == 0)) {
            return c;
        }
    }
    0
}
#[test]
fn hardware_modes() {
    assert_eq!(next_encoder(2, 10, 0, 0), 0);
    let mask = hardware_bit(4, 10) | hardware_bit(6, 8) | hardware_bit(8, 8);
    assert_eq!(next_encoder(2, 10, mask, 0), 4);
    assert_eq!(next_encoder(2, 8, mask, 0), 6);
    assert_eq!(next_encoder(6, 8, mask, 0), 8);
    assert_eq!(next_encoder(2, 8, mask, 22), 0);
    assert_eq!(next_encoder(8, 8, mask, 0), 0);
    for i in 1..CODECS.len() {
        assert_eq!(av1_mode(i), ENCODERS[i].contains("av1"))
    }
}
fn matches_output(v: &Value, c: usize, depth: u32) -> bool {
    let codec = if av1_mode(c) { "av1" } else { "hevc" };
    v["codec_name"] == codec
        && if depth == 10 {
            v["pix_fmt"] == "yuv420p10le"
        } else {
            matches!(v["pix_fmt"].as_str(), Some("yuv420p" | "yuvj420p"))
        }
}
const AUDIO: [&str; 3] = ["Copy", "Opus", "AAC"];
#[derive(Serialize, Deserialize, Clone)]
struct Opt {
    profile: usize,
    codec: usize,
    rate: u32,
    quality: u32,
    audio: usize,
    arate: u32,
    speed: usize,
    min: u32,
    recycle: bool,
    recursive: bool,
    depth: u32,
    samples: u32,
    #[serde(default)]
    adaptive: bool,
    #[serde(default)]
    economy: bool,
    #[serde(default)]
    retain: u32,
    #[serde(default)]
    crf: u32,
    #[serde(default)]
    limit: u32,
    #[serde(default)]
    gop: u32,
    #[serde(default)]
    hud: u32,
    #[serde(default)]
    hdr: bool,
    #[serde(default)]
    height: u32,
    #[serde(default)]
    fps: u32,
}
impl Default for Opt {
    fn default() -> Self {
        Self {
            profile: 0,
            codec: 0,
            rate: 7200,
            quality: 93,
            audio: 0,
            arate: 160,
            speed: 1,
            min: 5,
            recycle: false,
            recursive: false,
            depth: 10,
            samples: 3,
            adaptive: true,
            economy: false,
            retain: 0,
            crf: 0,
            limit: 0,
            gop: 0,
            hud: 90,
            hdr: false,
            height: 0,
            fps: 0,
        }
    }
}
#[derive(Serialize, Deserialize, Clone, Default)]
struct Job {
    #[serde(default,skip_serializing_if="Option::is_none")]
    bin: Option<recovery::Entry>,
    path: String,
    key: String,
    action: String,
    opt: Opt,
    status: String,
    output: String,
    note: String,
    codec: String,
    before: u64,
    after: u64,
    score: f64,
    seconds: f64,
    time: u64,
    elapsed: u64,
    #[serde(default)]
    work_seconds: f64,
    #[serde(default)]
    verify_seconds: f64,
    watched: bool,
    #[serde(default)]
    recompress: bool,
    #[serde(default)]
    audio_delta: i64,
    #[serde(default)]
    predicted: u64,
    #[serde(default)]
    backup: String,
    #[serde(default)]
    checksum: String,
    #[serde(default)]
    newhash: String,
}
#[derive(Serialize, Deserialize, Clone)]
struct Rule {
    path: String,
    opt: Opt,
    enabled: bool,
}
#[derive(Serialize, Deserialize, Default)]
struct Data {
    jobs: Vec<Job>,
    rules: Vec<Rule>,
    opt: Opt,
    #[serde(default)]
    ram_mb: u32,
    #[serde(default)]
    encoders: u32,
    idle: u32,
    block: String,
    cpu: u32,
    gpu: u32,
    seen: Vec<String>,
    #[serde(default)]
    watts: u32,
    #[serde(default)]
    thermal: u32,
    #[serde(default)]
    auto_bench: bool,
    #[serde(default)]
    hardware: String,
    #[serde(default)]
    list_view: bool,
    #[serde(default)]
    review_busy_cpu: bool,
    #[serde(default)]
    trims:HashMap<String,(u64,u64)>,
}
#[derive(Default)]
struct State {
    d: Data,
    reviewed: std::collections::HashSet<(usize,u64)>,
    reviewing: Option<usize>,
    stage: String,
    hold: String,
    cpu_only_hold: bool,
    active: Option<usize>,
    restart: bool,
    committing: bool,
    error: String,
}
type Shared = Arc<Mutex<State>>;
static STATE: OnceLock<Shared> = OnceLock::new();
fn state() -> &'static Shared {
    STATE.get().unwrap()
}
static PAUSE: AtomicBool = AtomicBool::new(false);
static STOP: AtomicBool = AtomicBool::new(false);
static EXIT: AtomicBool = AtomicBool::new(false);
static PID: AtomicU32 = AtomicU32::new(0);
fn persist(s: &State) -> R<()> {
        let p = home().join("library.json");
        let t = p.with_extension("tmp");
        let mut f = fs::File::create(&t)?;
        f.write_all(&serde_json::to_vec(&s.d)?)?;
        f.sync_all()?;
        drop(f);
        if p.exists() {
            fs::copy(&p, p.with_extension("bak"))?;
        }
        if unsafe {
            MoveFileExW(
                w(&t.to_string_lossy()).as_ptr(),
                w(&p.to_string_lossy()).as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        } == 0
        {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(())
}
fn save(s:&mut State) {
    if let Err(e) = persist(s) {
        s.error = e.to_string();
        PAUSE.store(true, SeqCst)
    }
}
fn stage(x: impl Into<String>) {
    state().lock().unwrap().stage = x.into()
}
fn cpu_hold(reason:&mut String,busy:f64,limit:u32)->bool {
    if !reason.is_empty() || busy<limit as f64 {return false}
    *reason=format!("CPU busy  {:.0}%",busy);
    true
}
#[test]
fn review_override_scope(){
    let mut s=State::default();
    s.cpu_only_hold=cpu_hold(&mut s.hold,80.,55);
    assert!(review_held(&s));
    s.d.review_busy_cpu=true;
    assert!(!review_held(&s));
    for guard in ["cod.exe running","Fullscreen application","GPU busy","Battery power","Low available memory","Load sensor unavailable"]{
        s.hold=guard.into();
        s.cpu_only_hold=cpu_hold(&mut s.hold,90.,55);
        assert!(review_held(&s));
        assert_eq!(s.hold,guard);
    }
}
fn review_held(s:&State)->bool {
    PAUSE.load(SeqCst) || (!s.hold.is_empty() && !(s.d.review_busy_cpu && s.cpu_only_hold))
}
fn media_blocked()->bool {
    if !review::ACTIVE.load(SeqCst) {return blocked()}
    review_held(&state().lock().unwrap())
}
fn blocked() -> bool {
    PAUSE.load(SeqCst) || !state().lock().unwrap().hold.is_empty()
}
fn wait() -> R<()> {
    loop {
        if STOP.load(SeqCst) || EXIT.load(SeqCst) || review::cancelled() {
            return Err("Stopped".into());
        }
        if !media_blocked() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(250))
    }
}
#[link(name = "ntdll")]
extern "system" {
    fn NtSuspendProcess(h: HANDLE) -> i32;
    fn NtResumeProcess(h: HANDLE) -> i32;
}
fn media_path(i: usize) -> Option<PathBuf> {
    let path = std::env::current_exe()
        .ok()?
        .with_file_name("media-paths.txt");
    let dir = PathBuf::from(fs::read_to_string(path).ok()?.lines().nth(i)?);
    dir.is_absolute().then_some(dir)
}
fn exe(i: u8) -> PathBuf {
    if i == 3 { return review::runtime(); }
    if i == 4 { return review::gpu_runtime(); }
    let n = ["ffmpeg.exe", "ffprobe.exe", "vmaf.exe"][i as usize];
    if let Some(dir) = media_path(0) {
        let file = dir.join(if i == 2 { "ffmpeg.exe" } else { n });
        if file.is_file() {
            return file;
        }
    }
    let p = std::env::current_exe()
        .unwrap()
        .with_file_name("tools")
        .join(n);
    if p.exists() {
        p
    } else if i == 2 {
        PathBuf::from(r"C:\Program Files\File Converter\ffmpeg.exe")
    } else {
        PathBuf::from(r"C:\Program Files\Lian-Li\L-Connect 3\x64").join(n)
    }
}
fn run(i: u8, args: &[&str]) -> R<String> {
    Ok(String::from_utf8_lossy(&run_bytes(i, args, false)?).into_owned())
}
fn run_bytes(i: u8, args: &[&str], black_scan: bool) -> R<Vec<u8>> {
    run_media(i,args,black_scan,None)
}
fn run_media(i:u8,args:&[&str],black_scan:bool,reader:Option<fn(std::process::ChildStdout)->std::io::Result<Vec<u8>>>)->R<Vec<u8>>{
    wait()?;
    let mut cmd = Command::new(exe(i));
    cmd.creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS)
        .stdin(Stdio::null())
        .env("SVT_LOG", "1")
        .stderr(Stdio::piped())
        .stdout(Stdio::piped());
    if i == 0 || i == 2 {
        cmd.args([
            "-nostdin",
            "-hide_banner",
            "-nostats",
            "-n",
            "-v",
            if i == 2 { "info" } else { "error" },
        ]);
    }
    let reporting = i == 0
        && args.windows(2).any(|v| v == ["-movflags", "+faststart"])
        && !args.contains(&"-t");
    if reporting {
        cmd.args(["-stats_period", "0.5", "-progress", "pipe:1"]);
    }
    let mut p = cmd
        .args(args)
        .spawn()
        .map_err(|e| format!("{}: {e}", exe(i).display()))?;
    PID.store(p.id(), SeqCst);
    let mut out = p.stdout.take().unwrap();
    let mut err = p.stderr.take().unwrap();
    let a = thread::spawn(move || -> std::io::Result<Vec<u8>> {
        if let Some(read)=reader {return read(out);}
        if black_scan {
            return black_frames::percentages(out);
        }
        let mut b = vec![];
        if reporting {
            live::parse(out)
        } else {
            out.read_to_end(&mut b)?;
        }
        Ok(b)
    });
    let b = thread::spawn(move || {
        let mut b = vec![];
        let _ = err.read_to_end(&mut b);
        b
    });
    let mut suspended = false;
    let status = loop {
        if let Some(v) = p.try_wait()? {
            break v;
        }
        if STOP.load(SeqCst) || EXIT.load(SeqCst) || review::cancelled() {
            let _ = p.kill();
            break p.wait()?;
        }
        let stop = media_blocked();
        if stop && i==4{
            let _=p.kill();
            break p.wait()?;
        }
        if stop != suspended {
            let h = p.as_raw_handle();
            let r = unsafe {
                if stop {
                    NtSuspendProcess(h)
                } else {
                    NtResumeProcess(h)
                }
            };
            if r != 0 {
                let _ = p.kill();
                break p.wait()?;
            }
            suspended = stop;
        }
        thread::sleep(Duration::from_millis(150));
    };
    PID.store(0, SeqCst);
    let stdout = a.join().unwrap();
    let stderr = b.join().unwrap();
    let log = String::from_utf8_lossy(&stderr);
    if !status.success() {
        return Err(format!(
            "Encoder stopped. {}",
            log.chars().take(450).collect::<String>()
        )
        .into());
    }
    Ok(if i == 2 { stderr } else { stdout? })
}
fn probe(p: &str, count: bool) -> R<Value> {
    let mut args = vec![
        "-v",
        "error",
        "-show_streams",
        "-show_format",
        "-of",
        "json",
    ];
    let limit = memory_workers().to_string();
    if limit != "0" {
        args.extend(["-threads", &limit]);
    }
    if count {
        args.push("-count_frames")
    }
    args.push(p);
    Ok(serde_json::from_str(&run(1, &args)?)?)
}
fn video(m: &Value) -> R<&Value> {
    let mut it = m["streams"]
        .as_array()
        .ok_or("Missing tracks")?
        .iter()
        .filter(|s| s["codec_type"] == "video");
    let v = it.next().ok_or("Missing video")?;
    if it.next().is_some() {
        return Err("Multiple video tracks".into());
    }
    Ok(v)
}
fn duration(m: &Value) -> R<f64> {
    Ok(m["format"]["duration"]
        .as_str()
        .ok_or("Unknown duration")?
        .parse()?)
}
fn score(p: &str, t: &str, s: f64, u: f64) -> R<f64> {
    measure(p, t, s, u, "")
}
fn transform(o: &Opt) -> String {
    let mut f = String::new();
    if o.height > 0 {
        f += &format!("scale=-2:{},", o.height)
    }
    if o.fps > 0 {
        f += &format!("fps={},", o.fps)
    }
    f
}
fn measure(p: &str, t: &str, s: f64, u: f64, filter: &str) -> R<f64> {
    let workers = match memory_workers() {
        0 => 5,
        n => n.min(5),
    };
    let log=run(2,&["-ss",&s.to_string(),"-t","1","-i",p,"-ss",&u.to_string(),"-t","1","-i",t,"-filter_complex",&format!("[0:v]{filter}scale=out_range=limited,format=yuv420p10le,setpts=PTS-STARTPTS[r];[1:v]scale=out_range=limited,format=yuv420p10le,setpts=PTS-STARTPTS[a];[a][r]libvmaf=n_threads={workers}:shortest=1[v]"),"-map","[v]","-f","null","-"])?;
    let n: f64 = log
        .split("VMAF score:")
        .nth(1)
        .and_then(|x| x.split_whitespace().next())
        .ok_or("VMAF unavailable")?
        .parse()?;
    if !n.is_finite() {
        return Err("Invalid score".into());
    }
    Ok(n)
}
struct Temp(String);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
fn encode(p: &str, t: &str, o: &Opt, c: usize, rate: u32, full: bool, s: Option<f64>) -> R<()> {
    let start = s.unwrap_or(0.).to_string();
    let mut a = vec!["-xerror"];
    let workers = memory_workers();
    let threads = workers.to_string();
    let svt = if workers > 0 {
        format!("tune=0:lp={workers}")
    } else {
        "tune=0".into()
    };
    let x265 = format!("pools={workers}:frame-threads=1");
    if workers > 0 {
        a.extend(["-threads", &threads, "-filter_threads", &threads]);
    }
    if s.is_some() {
        a.extend(["-ss", &start])
    }
    a.extend(["-i", p, "-map", "0:v:0"]);
    let ar = format!("{}k", o.arate);
    if s.is_some() {
        a.extend(["-t", "1"])
    } else {
        a.extend([
            "-map",
            "0:a?",
            "-map_metadata",
            "0",
            "-map_chapters",
            "0",
            "-c:a",
            ["copy", "libopus", "aac"][o.audio],
        ]);
        if o.audio != 0 {
            a.extend(["-b:a", &ar])
        }
    }
    let crf = o.crf.to_string();
    let gop = o.gop.to_string();
    let br = format!("{rate}k");
    let range = if full { "full" } else { "limited" };
    let fmt = match (c, o.depth) {
        (3..=8, 10) => "p010le",
        (3..=8, 8) => "nv12",
        (_, 10) => "yuv420p10le",
        _ => "yuv420p",
    };
    let vf = format!("scale=in_range={range}:out_range={range},format={fmt}");
    let vf = transform(o) + &vf;
    if c == 0 {
        a.extend(["-c:v", "copy"])
    } else {
        a.extend([
            "-c:v",
            ENCODERS[c],
            if c >= 7 { "-quality" } else { "-preset" },
            match c {
                1 => ["10", "8", "6"],
                2 => ["veryfast", "medium", "slow"],
                3 | 4 => ["p4", "p6", "p7"],
                5 | 6 => ["veryfast", "medium", "slow"],
                _ => ["speed", "balanced", "quality"],
            }[o.speed],
            "-b:v",
            &br,
            "-vf",
            &vf,
            "-color_range",
            if full { "pc" } else { "tv" },
            "-fps_mode",
            "passthrough",
        ]);
        if o.gop > 0 {
            a.extend(["-g", &gop])
        }
        if o.crf > 0 {
            let index = a.iter().position(|x| *x == "-b:v").unwrap();
            if c >= 5 {
                return Err("Choose bitrate mode for Intel or AMD encoding".into());
            }
            if matches!(c, 3 | 4) {
                a[index + 1] = "0";
                a.extend(["-cq", &crf])
            } else {
                a[index] = "-crf";
                a[index + 1] = &crf
            }
        }
        if c == 1 {
            a.extend(["-svtav1-params", &svt])
        } else {
            if c == 2 && workers > 0 {
                a.extend(["-x265-params", &x265]);
            }
            if !av1_mode(c) {
                a.extend(["-tag:v", "hvc1"])
            }
        }
    }
    a.extend(["-movflags", "+faststart", t]);
    run(0, &a)?;
    Ok(())
}
fn process(j: &mut Job) -> R<()> {
    let first = attempt(j);
    if let Err(e) = &first {
        if j.opt.codec == 0
            && j.action == "Convert"
            && j.output.is_empty()
            && matches!(
                e.to_string().as_str(),
                "Minimum savings not met"
                    | "Final score below target"
                    | "HUD score below threshold"
            )
        {
            let other = if j.codec == "AV1" { 2 } else { 1 };
            j.note += &format!("{}: {e}. Retrying {}.\n", j.codec, CODECS[other]);
            j.opt.codec = other;
            let r = attempt(j);
            j.opt.codec = 0;
            return r;
        }
    }
    first
}
fn attempt(j: &mut Job) -> R<()> {
    let p = j.path.as_str();
    let o = &j.opt;
    let audio = j.action == "Audio";
    let replace = o.recycle && j.action == "Convert";
    if key(p)? != j.key {
        return Err("Source changed".into());
    }
    let _readlock =
        std::os::windows::fs::OpenOptionsExt::share_mode(fs::OpenOptions::new().read(true), 5)
            .open(p)?;
    j.before = fs::metadata(p)?.len();
    stage("Reading tracks");
    let m = probe(p, false)?;
    let v = video(&m)?;
    if j.recompress {
        let current = v["codec_name"].as_str().unwrap_or("");
        if o.recycle || !matches!((current, o.codec), ("hevc", 1) | ("av1", 2)) {
            return Err("Already matching or unexpected video format".into());
        }
    }
    j.seconds = duration(&m)?;
    let streams = m["streams"].as_array().unwrap();
    let pix = v["pix_fmt"].as_str().unwrap_or("");
    let hdr = v["color_primaries"] == "bt2020"
        || v["color_transfer"] == "smpte2084"
        || v["color_transfer"] == "arib-std-b67";
    if !["yuv420p", "yuvj420p", "yuv420p10le"].contains(&pix)
        || hdr
            && (!o.hdr
                || o.depth != 10
                || replace
                || !pix.contains("10")
                || v["color_space"] != "bt2020nc")
    {
        return Err("HDR or unsupported color format. Original retained.".into());
    }
    if hdr {
        j.note += "HDR export: tags checked; SDR VMAF is diagnostic only. Keep master.\n";
    }
    if replace
        && (streams
            .iter()
            .any(|x| x["codec_type"] != "audio" && x["codec_type"] != "video")
            || pix.ends_with("10le") && o.depth == 8
            || p.starts_with(r"\\"))
    {
        return Err("Extra tracks, network path or precision loss. Use Keep originals.".into());
    }
    let na = streams
        .iter()
        .filter(|x| x["codec_type"] == "audio")
        .count();
    if audio && (na == 0 || o.audio == 0) {
        return Err("Choose AAC or Opus and a source with audio".into());
    }
    if o.audio != 0
        && streams
            .iter()
            .any(|x| x["channels"].as_u64().unwrap_or(0) > 2)
    {
        return Err("Use audio copy for surround".into());
    }
    let samples = if j.seconds < 4. { 1 } else { o.samples };
    let mut times: Vec<_> = (0..samples)
        .map(|i| ((i as f64 + 0.5) * j.seconds / samples as f64 - 0.5).max(0.))
        .collect();
    let full = v["color_range"] == "pc" || pix == "yuvj420p";
    let fps = v["avg_frame_rate"]
        .as_str()
        .and_then(|s| s.split_once('/'))
        .map(|(a, b)| a.parse::<f64>().unwrap_or(30.) / b.parse::<f64>().unwrap_or(1.).max(1.))
        .unwrap_or(30.);
    let mut adjusted = o.clone();
    if audio || v["height"].as_u64().unwrap_or_default() <= o.height as u64 {
        adjusted.height = 0
    }
    if audio || fps <= o.fps as f64 {
        adjusted.fps = 0
    }
    let o = &adjusted;
    let filter = transform(o);
    if !filter.is_empty() {
        if replace {
            return Err("Resize or frame reduction requires Keep original".into());
        }
        j.note += &format!("Reference adapted to {filter} for scoring.\n");
    }
    let area = v["width"].as_f64().unwrap_or(1920.) * v["height"].as_f64().unwrap_or(1080.);
    let base = if o.profile == 6 {
        o.rate
    } else {
        (o.rate as f64 * (area / 2073600.).powf(0.77) * (fps / 30.).powf(0.65)).clamp(450., 150000.)
            as u32
    };
    let base = lab::tune(o, p, &m, base);
    let game = matches!(o.profile, 1 | 2 | 7 | 8 | 9 | 10)
        || matches!(
            lab::classify(p),
            "Call of Duty" | "Warzone" | "Battlefield 6" | "Battlefield 2042" | "Battlefield" | "WARDOGS" | "Gameplay" | "Competitive FPS"
        );
    j.note += &format!(
        "{} • {:.2} fps • {} audio tracks\n",
        lab::classify(p),
        fps,
        na
    );
    if !audio && o.adaptive && game {
        stage("Sampling motion");
        if lab::motion(p, &mut times, fps, j.seconds).is_err() {
            j.note += "Motion scan unavailable. Using spaced samples.\n"
        }
    }
    {
        let mut m = live::meter().lock().unwrap();
        m.src = j.before;
        m.duration = j.seconds;
        m.format = format!(
            "{} × {}   •   {:.2} fps   •   {} audio tracks",
            v["width"], v["height"], fps, na
        );
    }
    j.predicted = 0;
    let mut best = (0usize, 0u32, 0f64, f64::MAX);
    let id = format!("{}-{}", std::process::id(), now());
    if !audio {
        for c in if o.codec == 0 || j.action == "Analyze" {
            vec![1, 2]
        } else {
            vec![o.codec]
        } {
            for rate in if o.profile == 6 || o.crf > 0 {
                vec![base]
            } else {
                vec![base, base * 14 / 10]
            } {
                let mut q = 0.;
                let started = Instant::now();
                let mut edge = 0.;
                let mut bytes = 0;
                for (k, &s) in times.iter().enumerate() {
                    stage(format!(
                        "Testing {}   /   {} kbps   /   sample {} of {}",
                        CODECS[c],
                        rate,
                        k + 1,
                        samples
                    ));
                    let path = home().join(format!("sample-{id}-{c}-{rate}-{k}.mp4"));
                    if path.exists() {
                        return Err("Temp collision".into());
                    }
                    let t = Temp(path.to_string_lossy().into());
                    encode(p, &t.0, o, c, rate, full, Some(s))?;
                    bytes += fs::metadata(&t.0)?.len();
                    q += measure(p, &t.0, s, 0., &filter)?;
                    if game {
                        edge += lab::hud(p, &t.0, s, 0., &filter)?.0
                    }
                }
                q /= samples as f64;
                let estimate = (if o.crf > 0 {
                    bytes as f64 / samples as f64
                } else {
                    0.2 * bytes as f64 / samples as f64 + 0.8 * rate as f64 * 125.
                }) * j.seconds;
                j.note += &format!(
                    "{}   {}    {:.2} VMAF    ~{} video\n",
                    CODECS[c],
                    if o.crf > 0 {
                        format!("CQ {}", o.crf)
                    } else {
                        format!("{} kbps", rate)
                    },
                    q,
                    size(estimate as u64)
                );
                edge /= samples as f64;
                if game {
                    j.note += &format!("   HUD bands SSIM {edge:.4}\n");
                }
                let pass = q >= o.quality as f64 && (!game || edge >= o.hud as f64 / 100.);
                let cost = if pass {
                    estimate
                        * (1. + (100. - q).max(0.) * 0.025)
                        * (if o.economy {
                            1. + started.elapsed().as_secs_f64() / 100.
                        } else {
                            1.
                        })
                } else {
                    1e12 - q * 1e6
                };
                if cost < best.3 {
                    best = (c, rate, q, cost);
                    if pass {
                        j.predicted = estimate as u64
                            + if o.audio == 0 {
                                lab::audio_bytes(&m)
                            } else {
                                (na as f64 * o.arate as f64 * 125. * j.seconds) as u64
                            }
                    }
                }
                if pass {
                    break;
                }
            }
        }
        j.codec = CODECS[best.0].into();
        j.score = best.2;
        if j.action == "Analyze" {
            j.status = "Analyzed".into();
            if j.predicted > 0 {
                j.note += &format!(
                    "With audio ~{}  /  estimated reduction {}\n",
                    size(j.predicted),
                    size(j.before.saturating_sub(j.predicted))
                );
            }
            if best.3 >= 9e11 {
                j.note += "No sample reached the target."
            }
            return Ok(());
        }
        if best.3 >= 9e11 {
            return Err("Below sample quality target".into());
        }
    } else {
        j.predicted = j
            .before
            .saturating_sub(lab::audio_bytes(&m))
            .saturating_add((na as f64 * o.arate as f64 * 125. * j.seconds) as u64);
        j.codec = "Audio".into()
    }
    let dest = Path::new(p).with_extension(format!("bitwise.{}.mp4", j.codec.replace('.', "")));
    let finalpath = Path::new(p).with_extension("mp4");
    if dest.exists()
        || replace && finalpath.exists() && !p.eq_ignore_ascii_case(&finalpath.to_string_lossy())
    {
        return Err("Output name already exists".into());
    }
    let tmp = format!("{p}.bitwise-{id}.mp4");
    if Path::new(&tmp).exists() {
        return Err("Output conflict".into());
    }
    let t = Temp(tmp);
    let mut free = 0;
    unsafe {
        if GetDiskFreeSpaceExW(
            w(&Path::new(p).parent().unwrap().to_string_lossy()).as_ptr(),
            &mut free,
            null_mut(),
            null_mut(),
        ) == 0
            || free < j.before.max((best.1 as f64 * j.seconds * 150.) as u64) + 100000000
        {
            return Err("Insufficient free space".into());
        }
    }
    let digest = if replace { hash(p)? } else { String::new() };
    live::start(j, best.1);
    stage(format!("Encoding {}   /   {} kbps", j.codec, best.1));
    encode(p, &t.0, o, best.0, best.1, full, None)?;
    j.after = fs::metadata(&t.0)?.len();
    live::meter().lock().unwrap().bytes = j.after;
    if o.limit > 0 && j.after > o.limit as u64 * 1_000_000 {
        return Err("File size cap exceeded".into());
    }
    if j.after >= j.before || j.after * 100 > j.before * (100 - o.min) as u64 {
        return Err("Minimum savings not met".into());
    }
    {
        let mut m = live::meter().lock().unwrap();
        m.verify_at = Some(m.work);
    }
    stage("Verifying frames, duration and audio");
    let a = probe(p, true)?;
    let b = probe(&t.0, true)?;
    let x = video(&a)?;
    let y = video(&b)?;
    j.audio_delta = lab::audio_bytes(&a) as i64 - lab::audio_bytes(&b) as i64;
    if hdr
        && ["color_space", "color_transfer", "color_primaries"]
            .iter()
            .any(|&k| x[k] != y[k])
    {
        return Err("HDR tag mismatch".into());
    }
    if (!audio && !matches_output(y, best.0, o.depth))
        || x["nb_read_frames"].is_null()
        || (o.fps == 0 && x["nb_read_frames"] != y["nb_read_frames"])
        || (o.fps > 0
            && (y["nb_read_frames"].as_str().unwrap_or("0").parse::<f64>()?
                - j.seconds * o.fps as f64)
                .abs()
                > 2.)
        || (o.height == 0 && (x["width"] != y["width"] || x["height"] != y["height"]))
        || (o.height > 0 && y["height"] != o.height)
        || (duration(&b)? - j.seconds).abs() > 0.15
        || b["streams"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|s| s["codec_type"] == "audio")
            .count()
            != na
    {
        return Err("Track or frame mismatch".into());
    }
    if na > 0 && o.audio == 0 {
        let sum = |f: &str| {
            run(
                0,
                &[
                    "-i",
                    f,
                    "-map",
                    "0:a",
                    "-c",
                    "copy",
                    "-f",
                    "streamhash",
                    "-hash",
                    "sha256",
                    "-",
                ],
            )
        };
        if sum(p)? != sum(&t.0)? {
            return Err("Audio hash mismatch".into());
        }
    }
    if replace {
        stage("Verifying every frame for new black frames");
        let expected = y["nb_read_frames"]
            .as_str()
            .ok_or("Missing decoded frame count")?
            .parse::<usize>()?;
        black_frames::verify(p, &t.0, o, expected)
            .map_err(|e| format!("Black-frame check failed. Original kept. {e}"))?;
        j.note += &format!("Compared {expected} frames. No new black frames.\n");
    } else {
        run(
            0,
            &[
                "-xerror", "-i", &t.0, "-map", "0:v", "-map", "0:a?", "-f", "null", "-",
            ],
        )?;
    }
    if !audio {
        stage("Checking final VMAF");
        let mut q = 0.;
        for &s in &times {
            q += measure(p, &t.0, s, s, &filter)?
        }
        j.score = q / samples as f64;
        j.note += &lab::fidelity(p, &t.0, times[times.len() / 2], &filter)?;
        if game {
            let mut edge = 0.;
            for &s in &times {
                edge += lab::hud(p, &t.0, s, s, &filter)?.0
            }
            edge /= samples as f64;
            j.note += &format!("Final HUD bands SSIM {edge:.4}\n");
            if edge < o.hud as f64 / 100. {
                return Err("HUD score below threshold".into());
            }
        }
        if j.score < o.quality as f64 {
            return Err("Final score below target".into());
        }
    }
    wait()?;
    if key(p)? != j.key {
        return Err("Source changed".into());
    }
    fs::File::options()
        .write(true)
        .open(&t.0)?
        .set_modified(fs::metadata(p)?.modified()?)?;
    // Serialize the final commit boundary with changes from the preset menu.
    {
        let mut s = state().lock().unwrap();
        if s.restart || STOP.load(SeqCst) || EXIT.load(SeqCst) {
            return Err("Cancelled before commit".into());
        }
        s.committing = true;
    }
    move_new(&t.0, &dest)?;
    j.output = dest.to_string_lossy().into();
    j.status = "Saved".into();
    if replace {
        let _verified =
            std::os::windows::fs::OpenOptionsExt::share_mode(fs::OpenOptions::new().read(true), 1)
                .open(&dest)?;
        let _guard =
            std::os::windows::fs::OpenOptionsExt::share_mode(fs::OpenOptions::new().read(true), 5)
                .open(p)?;
        if hash(p)? != digest || key(p)? != j.key {
            return Err("Source changed".into());
        }
        wait()?;
        if o.retain > 0 {
            let backup = format!("{p}.bitwise-recovery-{digest}.bak");
            j.newhash = hash(&j.output)?;
            j.checksum = digest;
            move_new(p, Path::new(&backup))?;
            j.backup = backup;
        } else {
            recycle(p)?;
        }
        j.status = "Replaced".into();
        drop(_verified);
        move_new(&j.output, &finalpath)?;
        j.output = finalpath.to_string_lossy().into();
    }
    Ok(())
}
fn move_new(p: &str, t: &Path) -> R<()> {
    if unsafe {
        MoveFileExW(
            w(p).as_ptr(),
            w(&t.to_string_lossy()).as_ptr(),
            MOVEFILE_WRITE_THROUGH,
        )
    } == 0
    {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

fn recycle(p: &str) -> R<()> {
    use windows::{
        core::PCWSTR,
        Win32::{System::Com::*, UI::Shell::*},
    };
    unsafe {
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER)?;
        let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(w(p).as_ptr()), None)?;
        op.SetOperationFlags(
            FOFX_RECYCLEONDELETE | FOF_ALLOWUNDO | FOF_SILENT | FOF_NOERRORUI | FOF_NOCONFIRMATION,
        )?;
        op.DeleteItem(&item, None)?;
        op.PerformOperations()?;
        if op.GetAnyOperationsAborted()?.as_bool() || Path::new(p).exists() {
            return Err("Recycle cancelled".into());
        }
    }
    Ok(())
}
fn isvideo(p: &str) -> bool {
    let l = p.to_lowercase();
    !l.contains(".bitwise")
        && [
            "mp4", "mkv", "mov", "webm", "avi", "ts", "mts", "m4v", "m2ts",
        ]
        .contains(&l.rsplit('.').next().unwrap_or(""))
}
fn files(p: &str, rec: bool, out: &mut Vec<String>) {
    if let Ok(entries) = fs::read_dir(p) {
        for e in entries.flatten() {
            let path = e.path().to_string_lossy().to_string();
            if let Ok(m) = fs::symlink_metadata(&path) {
                if m.file_attributes() & 1024 != 0 {
                    continue;
                }
                if m.is_dir() && rec {
                    files(&path, rec, out)
                } else if m.is_file() && isvideo(&path) {
                    out.push(path)
                }
            }
        }
    }
}
fn queue(paths: Vec<String>, o: Opt, action: &str, source: Option<&str>) {
    let watched = source.is_some();
    let list: Vec<_> = paths
        .into_iter()
        .filter(|x| isvideo(x))
        .filter_map(|p| Some((key(&p).ok()?, p)))
        .collect();
    let mut s = state().lock().unwrap();
    let mut added = 0;
    for (k, p) in list {
        if (watched && s.d.seen.contains(&k))
            || s.d
                .jobs
                .iter()
                .any(|j| j.output.eq_ignore_ascii_case(&p) && s.d.seen.contains(&k))
            || s.d.jobs.iter().any(|j| {
                j.key == k
                    && (watched
                        || j.status == "Queued"
                        || j.status == "Running"
                        || j.status == "Replaced")
            })
        {
            continue;
        }
        let mut tuned = if let Some(folder) = source {
            let Some(idx) = source_rule(&s.d.rules, &p) else {
                continue;
            };
            let rule = &s.d.rules[idx];
            if !rule.enabled || rule.path != folder {
                continue;
            }
            rule.opt.clone()
        } else {
            o.clone()
        };
        if tuned.profile == 0 && tuned.adaptive {
            match lab::classify(&p) {
                "Call of Duty" | "Warzone" | "Competitive FPS" => {
                    tuned.profile = 2;
                    tuned.quality = 95;
                    tuned.rate = 11000
                }
                "Gameplay" | "Battlefield 6" | "Battlefield" | "Battlefield 2042" | "WARDOGS" => {
                    tuned.profile = 1;
                    tuned.quality = 94;
                    tuned.rate = 8500
                }
                "Camera" => {
                    tuned.profile = 3;
                    tuned.quality = 95;
                    tuned.rate = 10000
                }
                _ => (),
            }
        }
        s.d.jobs.push(Job {
            path: p,
            key: k,
            action: action.into(),
            opt: tuned,
            status: "Queued".into(),
            watched,
            ..Default::default()
        });
        added += 1;
    }
    if added > 0 {
        save(&mut s)
    }
}
fn watch() {
    let mut prev = HashMap::new();
    while !EXIT.load(SeqCst) {
        if blocked() {
            thread::sleep(Duration::from_secs(3));
            continue;
        }
        let rules = state().lock().unwrap().d.rules.clone();
        let mut next = HashMap::new();
        for r in rules.into_iter().filter(|r| r.enabled) {
            let mut list = vec![];
            files(&r.path, r.opt.recursive, &mut list);
            let mut ready = vec![];
            for p in list {
                if let Ok(k) = key(&p) {
                    let start = *prev.get(&k).unwrap_or(&now());
                    if now().saturating_sub(start) >= 60
                        && std::os::windows::fs::OpenOptionsExt::share_mode(
                            fs::OpenOptions::new().read(true),
                            0,
                        )
                        .open(&p)
                        .is_ok()
                    {
                        ready.push(p)
                    }
                    next.insert(k, start);
                }
            }
            if !ready.is_empty() {
                queue(ready, r.opt, "Convert", Some(&r.path));
            }
        }
        prev = next;
        thread::sleep(Duration::from_secs(15));
    }
}
fn worker() {
    unsafe {
        CoInitializeEx(null(), COINIT_APARTMENTTHREADED as _);
    }
    let mut expiry = 0;
    while !EXIT.load(SeqCst) {
        thread::sleep(Duration::from_millis(500));
        update::swap();
        if EXIT.load(SeqCst) {
            break;
        }
        if studio::TASK.load(SeqCst) {
            continue;
        }
        if !blocked() && now() > expiry {
            recovery::expire();
            lab::release_old();
            expiry = now() + 3600;
        }
        let (i, mut j) = {
            let mut s = state().lock().unwrap();
            if EXIT.load(SeqCst) || studio::TASK.load(SeqCst) {
                continue;
            }
            if review_held(&s) {continue}
            let reviews_only=!s.hold.is_empty();
            if !reviews_only {
                if let Some(job)=trim::take(){
                    drop(s);
                    trim::execute(job);
                    continue;
                }
            }
            if let Some(job)=if reviews_only {None}else{montage::take()}{
                drop(s);
                montage::execute(job);
                continue;
            }
            let Some(i) = (if reviews_only {None}else{s.d.jobs.iter().position(|j| j.status == "Queued")}) else {
                if let Some((path,seconds,flags))=review::next(&mut s){
                    studio::TASK.store(true,SeqCst);
                    STOP.store(false,SeqCst);
                    review::ACTIVE.store(true,SeqCst);
                    s.stage="Reviewing clip motion".into();
                    drop(s);
                    review::process_one(path,seconds,flags);
                }
                continue;
            };
            STOP.store(false, SeqCst);
            s.active = Some(i);
            s.committing = false;
            s.restart = false;
            live::reset();
            s.d.jobs[i].status = "Running".into();
            save(&mut s);
            (i, s.d.jobs[i].clone())
        };
        let start = Instant::now();
        if let Err(e) = process(&mut j) {
            if j.status == "Running" {
                j.status = if STOP.load(SeqCst) {
                    "Stopped"
                } else {
                    "Skipped"
                }
                .into()
            }
            j.note += &e.to_string()
        }
        j.elapsed = start.elapsed().as_secs();
        {
            let m = live::meter().lock().unwrap();
            j.work_seconds = m.work;
            j.verify_seconds = m.verify_at.map_or(0., |n| (m.work - n).max(0.));
        }
        j.time = now();
        let mut s = state().lock().unwrap();
        STOP.store(false, SeqCst);
        if s.restart && !s.committing {
            s.d.jobs[i].status = "Queued".into();
            s.active = None;
            s.restart = false;
            s.stage.clear();
            live::reset();
            save(&mut s);
            continue;
        }
        s.committing = false;
        if let Ok(k) = key(&j.output) {
            s.d.seen.push(k)
        }
        s.d.jobs[i] = j;
        s.active = None;
        s.stage.clear();
        save(&mut s);
    }
}
// Resident memory target in MB. 0 follows installed memory, 1 selects the compact profile.
static BUDGET: AtomicU32 = AtomicU32::new(0);
static RESIDENT: AtomicU32 = AtomicU32::new(0);
static HIGH_RAM: AtomicBool = AtomicBool::new(false);
fn memory_target(setting: u32, physical: u64) -> u32 {
    match setting {
        0 if physical > 0 && physical <= 8192 => 1536,
        0 => 0,
        1 => 1024,
        n => n.clamp(256, 262144),
    }
}
fn memory_info() -> (u64, u64) {
    unsafe {
        use windows_sys::Win32::System::SystemInformation::*;
        let mut m: MEMORYSTATUSEX = zeroed();
        m.dwLength = std::mem::size_of_val(&m) as u32;
        if GlobalMemoryStatusEx(&mut m) == 0 {
            return (0, 0);
        }
        (m.ullTotalPhys >> 20, m.ullAvailPhys >> 20)
    }
}
fn set_budget(mode: u32) {
    let target = memory_target(mode, memory_info().0);
    BUDGET.store(target, SeqCst);
    HIGH_RAM.store(target != 0 && RESIDENT.load(SeqCst) >= target, SeqCst);
    live::trim_cache();
}
#[test]
#[ignore = "runs isolated software encodes with FFmpeg"]
fn memory_encode_smoke() {
    STATE.set(Default::default()).ok().unwrap();
    let dir = std::env::temp_dir().join(format!("BitWise-RAM-{}-{}", std::process::id(), now()));
    fs::create_dir(&dir).unwrap();
    {
        let source = Temp(dir.join("test.mp4").to_string_lossy().into_owned());
        run(
            0,
            &[
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=640x360:rate=30:duration=2",
                "-c:v",
                "libx264",
                "-crf",
                "12",
                &source.0,
            ],
        )
        .unwrap();
        for (mode, codec) in [(1, 1), (512, 2)] {
            set_budget(mode);
            let out = Temp(
                dir.join(format!("out{codec}.mp4"))
                    .to_string_lossy()
                    .into_owned(),
            );
            encode(&source.0, &out.0, &Opt::default(), codec, 1200, false, None).unwrap();
            let metadata = probe(&out.0, true).unwrap();
            let v = video(&metadata).unwrap();
            assert!(matches_output(v, codec, 10));
            assert_eq!(v["nb_read_frames"], "60");
            assert!(score(&source.0, &out.0, 0., 0.).unwrap() > 0.);
        }
    }
    fs::remove_dir(dir).unwrap();
}
fn memory_workers() -> usize {
    memory_threads(
        BUDGET.load(SeqCst),
        thread::available_parallelism().map_or(1, |n| n.get()),
    )
}
fn memory_threads(budget: u32, cores: usize) -> usize {
    if budget == 0 {
        return 0;
    }
    ((budget as usize / 512).clamp(1, 6)).min(cores.max(1))
}
unsafe fn working_set(pid: u32) -> u64 {
    use windows_sys::Win32::System::ProcessStatus::*;
    let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, 0, pid);
    if h.is_null() {
        return 0;
    }
    let mut info: PROCESS_MEMORY_COUNTERS = zeroed();
    let bytes = std::mem::size_of_val(&info) as u32;
    info.cb = bytes;
    let ok = GetProcessMemoryInfo(h, &mut info, bytes);
    CloseHandle(h);
    if ok != 0 {
        info.WorkingSetSize as u64
    } else {
        0
    }
}
#[test]
fn memory_modes() {
    assert_eq!(memory_target(0, 65536), 0);
    assert_eq!(memory_target(0, 4096), 1536);
    assert_eq!(memory_target(1, 32768), 1024);
    assert_eq!(memory_target(768, 8192), 768);
    assert_eq!(memory_threads(768, 16), 1);
    assert_eq!(memory_threads(4096, 2), 2);
    assert_eq!(memory_threads(0, 16), 0);
    assert!(memory_info().0 > 0);
    assert!(unsafe { working_set(std::process::id()) } > 0);
}
unsafe fn monitor() {
    let (mut query, mut cpu, mut gpu) = (0, 0, 0);
    PdhOpenQueryW(null(), 0, &mut query);
    PdhAddEnglishCounterW(
        query,
        w(r"\Process(*)\% Processor Time").as_ptr(),
        0,
        &mut cpu,
    );
    PdhAddEnglishCounterW(
        query,
        w(r"\GPU Engine(*)\Utilization Percentage").as_ptr(),
        0,
        &mut gpu,
    );
    let cores = thread::available_parallelism()
        .map(|x| x.get())
        .unwrap_or(1) as f64;
    let mut temp_tick = 0u64;
    let mut first = true;
    while !EXIT.load(SeqCst) {
        let (block, idle, c, g) = {
            let s = state().lock().unwrap();
            (s.d.block.to_lowercase(), s.d.idle, s.d.cpu, s.d.gpu)
        };
        let mut reason = String::new();
        if temp_tick % 5 == 0 {
            studio::TEMP.store(lab::temperature().unwrap_or(0), SeqCst)
        }
        temp_tick += 1;
        let temp = studio::TEMP.load(SeqCst);
        if temp >= state().lock().unwrap().d.thermal {
            reason = format!("GPU temperature {temp} °C")
        }
        PdhCollectQueryData(query);
        let mut busy = 0.;
        let mut engines = HashMap::new();
        for counter in [cpu, gpu] {
            let (mut bytes, mut count) = (0, 0);
            PdhGetFormattedCounterArrayW(
                counter,
                PDH_FMT_DOUBLE | PDH_FMT_NOCAP100,
                &mut bytes,
                &mut count,
                null_mut(),
            );
            let mut buf = vec![0u64; bytes as usize / 8 + 2];
            let ptr = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
            if bytes == 0
                || PdhGetFormattedCounterArrayW(
                    counter,
                    PDH_FMT_DOUBLE | PDH_FMT_NOCAP100,
                    &mut bytes,
                    &mut count,
                    ptr,
                ) != 0
            {
                reason = "Load sensor unavailable".into();
                continue;
            }
            for i in 0..count as usize {
                let x = &*ptr.add(i);
                let mut len = 0;
                while *x.szName.add(len) != 0 {
                    len += 1
                }
                let n = String::from_utf16_lossy(std::slice::from_raw_parts(x.szName, len))
                    .to_lowercase();
                let v = x.FmtValue.Anonymous.doubleValue;
                if x.FmtValue.CStatus > 1 || v <= 0. {
                    continue;
                }
                if counter == cpu {
                    if !matches!(
                        n.split('#').next().unwrap(),
                        "idle" | "_total" | "ffmpeg" | "ffprobe" | "vmaf"
                    ) {
                        busy += v / cores
                    }
                } else if !n.starts_with(&format!("pid_{}_", PID.load(SeqCst))) {
                    *engines
                        .entry(n.splitn(3, '_').nth(2).unwrap_or("").to_string())
                        .or_insert(0.) += v;
                }
            }
        }
        if first {
            reason = "Checking system load".into();
            first = false
        }
        if engines.values().any(|&v| v >= g as f64) {
            reason = "GPU busy".into()
        }
        let mut power = zeroed();
        if GetSystemPowerStatus(&mut power) != 0 && power.ACLineStatus == 0 {
            reason = "Battery power".into()
        }
        let mut input = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as _,
            dwTime: 0,
        };
        if GetLastInputInfo(&mut input) != 0
            && GetTickCount().wrapping_sub(input.dwTime) < idle * 60000
        {
            reason = format!("Waiting for {idle} min idle")
        }
        let h = GetForegroundWindow();
        let mut front = 0;
        GetWindowThreadProcessId(h, &mut front);
        let mut fullscreen = false;
        let mut rc = zeroed();
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as _;
        let mut cl = [0; 128];
        GetClassNameW(h, cl.as_mut_ptr(), 128);
        if GetWindowRect(h, &mut rc) != 0
            && GetMonitorInfoW(MonitorFromWindow(h, 2), &mut mi) != 0
            && !matches!(&*str16(&cl), "Progman" | "WorkerW" | "Shell_TrayWnd")
        {
            let r = mi.rcMonitor;
            if rc.top == r.top && rc.left == r.left && rc.right == r.right && rc.bottom == r.bottom
            {
                fullscreen = true;
            }
        }
        let own = std::process::id();
        let mut ram = working_set(own);
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        let mut pe: PROCESSENTRY32W = zeroed();
        pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as _;
        if Process32FirstW(snap, &mut pe) == 0 {
            reason="Checking running games".into();
        } else {
            loop {
                let n = str16(&pe.szExeFile).to_lowercase();
                if pe.th32ParentProcessID == own
                    && matches!(n.as_str(), "ffmpeg.exe" | "ffprobe.exe" | "vmaf.exe")
                {
                    ram += working_set(pe.th32ProcessID);
                }
                if pe.th32ProcessID == front && n == "chatgpt.exe" {
                    fullscreen = false;
                }
                if matches!(n.as_str(),"bf6.exe"|"bf2042.exe"|"wardogs.exe"|"cod.exe"|"cod25.exe"|"cod26.exe") || block
                    .split(',')
                    .any(|s| s.trim().trim_end_matches(".exe") == n.trim_end_matches(".exe"))
                {
                    reason = format!("{} running", n);
                }
                if Process32NextW(snap, &mut pe) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
        let used = (ram / 1_000_000) as u32;
        RESIDENT.store(used, SeqCst);
        let target = BUDGET.load(SeqCst);
        let (physical, free) = memory_info();
        let pressure = physical > 0 && free < (physical / 20).clamp(256, 1024);
        HIGH_RAM.store(pressure || (target > 0 && used >= target), SeqCst);
        if HIGH_RAM.load(SeqCst) {
            live::trim_cache();
        }
        if pressure && reason.is_empty() && state().lock().unwrap().active.is_none() {
            reason = "Low available memory".into();
        }
        if fullscreen && reason.is_empty() {
            reason = "Fullscreen application".into()
        }
        let cpu_only_hold=cpu_hold(&mut reason,busy,c);
        if cfg!(debug_assertions) && std::env::args().any(|x| x == "--sensors") {
            let _ = fs::write(
                "sensors.txt",
                format!("{reason} / CPU {busy} / GPU {engines:?}"),
            );
        }
        {
            let mut s=state().lock().unwrap();
            s.cpu_only_hold=cpu_only_hold;
            s.hold=reason;
        }
        thread::sleep(Duration::from_secs(3));
    }
    PdhCloseQuery(query);
}
#[link(name = "kernel32")]
extern "system" {
    fn GetTickCount() -> u32;
}

const PDH_FMT_NOCAP100: u32 = 0x8000;
mod black_frames;
mod export;
mod installer;
mod lab;
mod library;
mod review;
mod hud;
mod gun;
mod montage;
mod popup;
mod recovery;
mod trim;
mod seek;
mod live;
mod playback;
mod studio;
mod update;
use windows_sys::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForSystem, GetDpiForWindow, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
fn main() {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    if installer::handle_launch() {
        return;
    }
    update::startup();
    if std::env::args().any(|x| x == "--verify-release") {
        let _ = fs::write(
            home().join("release-check.txt"),
            update::latest(true).unwrap_or_else(|e| e.to_string()),
        );
        return;
    }
    unsafe {
        CoInitializeEx(null(), COINIT_APARTMENTTHREADED as _);
    }
    let _ = fs::create_dir_all(home());
    let p = home().join("library.json");
    let mut s = State::default();
    s.hold = "Checking load".into();
    s.d.block="cod,cod22,cod23,cod24,modernwarfare,cs2,r5apex,valorant-win64-shipping,fortniteclient-win64-shipping,blender,sldworks,Adobe Premiere Pro".into();
    s.d.cpu = 55;
    s.d.gpu = 40;
    s.d.watts = 150;
    s.d.thermal = 85;
    if cfg!(debug_assertions) && std::env::args().any(|x| x == "--watch-check") {
        if p.exists() {
            return;
        }
        STATE.set(Arc::new(Mutex::new(s))).ok();
        thread::spawn(|| unsafe { monitor() });
        let r = lab::isolated_watch().unwrap_or_else(|e| format!("Failed: {e}"));
        fs::write(home().join("watch-results.txt"), r).unwrap();
        return;
    }
    if cfg!(debug_assertions) && std::env::args().nth(1).as_deref() == Some("--test") {
        STATE.set(Arc::new(Mutex::new(s))).ok();
        thread::spawn(|| unsafe { monitor() });
        thread::sleep(Duration::from_secs(5));
        let hold = state().lock().unwrap().hold.clone();
        fs::write("guard.txt", hold).unwrap();
        if blocked() {
            return;
        }
        let path = std::env::args().nth(2).unwrap();
        let mut j = Job {
            key: key(&path).unwrap(),
            path,
            action: "Convert".into(),
            status: "Running".into(),
            opt: Opt {
                rate: 7200,
                quality: 93,
                profile: 1,
                min: 0,
                samples: 3,
                recycle: std::env::args().nth(3).as_deref() == Some("recycle"),
                ..Default::default()
            },
            ..Default::default()
        };
        if let Err(e) = process(&mut j) {
            j.status = "Skipped".into();
            j.note += &e.to_string()
        }
        fs::write("test.json", serde_json::to_vec(&j).unwrap()).unwrap();
        return;
    }
    if cfg!(debug_assertions) && std::env::args().any(|x| x == "--sensors") {
        STATE.set(Arc::new(Mutex::new(s))).ok();
        thread::spawn(|| unsafe { monitor() });
        thread::sleep(Duration::from_secs(9));
        return;
    }
    if std::env::args().any(|x| x == "--check") {
        STATE.set(Arc::new(Mutex::new(s))).ok();
        thread::spawn(|| unsafe { monitor() });
        thread::sleep(Duration::from_secs(7));
        let result = (|| -> R<String> {
            let hold = state().lock().unwrap().hold.clone();
            if !hold.is_empty() {
                return Ok(format!("Deferred: {hold}"));
            }
            let path = home().join(format!("validation-{}.mp4", std::process::id()));
            if path.exists() {
                return Err("Test file exists".into());
            }
            let src = Temp(path.to_string_lossy().into());
            run(
                0,
                &[
                    "-f",
                    "lavfi",
                    "-i",
                    "testsrc2=size=640x360:rate=60",
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=frequency=440:sample_rate=48000",
                    "-t",
                    "4",
                    "-c:v",
                    "libx264",
                    "-crf",
                    "8",
                    "-c:a",
                    "aac",
                    "-ac",
                    "2",
                    "-b:a",
                    "320k",
                    &src.0,
                ],
            )?;
            let j = Job {
                key: key(&src.0)?,
                path: src.0.clone(),
                action: "Convert".into(),
                status: "Running".into(),
                opt: Opt {
                    rate: 900,
                    quality: 50,
                    profile: 6,
                    min: 0,
                    samples: 1,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut results = String::new();
            for (codec, audio, action) in [
                (0, 0, "Analyze"),
                (1, 0, "Convert"),
                (2, 1, "Convert"),
                (3, 2, "Convert"),
                (0, 1, "Audio"),
                (0, 0, "Convert"),
                (2, 0, "Custom"),
            ] {
                let mut test = j.clone();
                test.opt.codec = codec;
                test.opt.audio = audio;
                test.opt.arate = 64;
                test.opt.profile = if action == "Audio" { 6 } else { 1 };
                test.opt.rate = 1700;
                test.action = action.into();
                if action == "Custom" {
                    test.opt.crf = 24;
                    test.opt.height = 240;
                    test.opt.fps = 30;
                    test.opt.gop = 60;
                    test.opt.profile = 6;
                }
                let start = Instant::now();
                let status = process(&mut test);
                results += &format!(
                    "{} / {} / {}: {} ({:.1}s) {} -> {} score {:.2}\n{}\n",
                    action,
                    CODECS[codec],
                    AUDIO[audio],
                    match status {
                        Ok(()) => test.status.clone(),
                        Err(e) => format!("Failed: {e}"),
                    },
                    start.elapsed().as_secs_f64(),
                    test.before,
                    test.after,
                    test.score,
                    test.note
                );
                fs::write(home().join("check.txt"), &results)?;
                if !test.output.is_empty() {
                    fs::remove_file(&test.output)?;
                }
            }
            let mut swap = j.clone();
            swap.opt.codec = 1;
            swap.opt.recycle = true;
            swap.opt.retain = 7;
            let orig = hash(&src.0)?;
            process(&mut swap)?;
            if swap.status != "Replaced" || hash(&swap.backup)? != orig {
                return Err("Recovery verification failed".into());
            }
            fs::remove_file(&swap.backup)?;
            results += "Recovery replacement: verified original digest and converted output\n";
            results += &lab::bench()?;
            return Ok(results);
        })();
        let _ = fs::write(
            home().join("check.txt"),
            result.unwrap_or_else(|err| format!("Failed: {err}")),
        );
        return;
    }
    if p.exists() {
        if let Ok(d) = serde_json::from_slice::<Data>(&fs::read(p).unwrap_or_default()) {
            s.d = d
        } else {
            unsafe {
                MessageBoxW(
                    null_mut(),
                    w("Could not read library.json. Your history is unchanged.").as_ptr(),
                    w("BitWise Video").as_ptr(),
                    16,
                );
            }
            return;
        }
    }
    if s.d.watts == 0 {
        s.d.watts = 150
    }
    if s.d.thermal == 0 {
        s.d.thermal = 85
    }
    for j in &mut s.d.jobs {
        if j.status == "Running" {
            j.status = if !j.opt.recycle && key(&j.path).ok().as_ref() == Some(&j.key) {
                "Queued"
            } else {
                "Interrupted"
            }
            .into()
        }
    }
    if s.d.hardware != lab::hardware() {
        s.d.encoders = 0;
    }
    set_budget(s.d.ram_mb);
    STATE.set(Arc::new(Mutex::new(s))).ok();
    review::init();
    unsafe { ui() }
}

const BG: u32 = 0x0c111c;
const PANEL: u32 = 0x161f30;
const LINE: u32 = 0x273449;
const MINT: u32 = 0x62e7c1;
const FG: u32 = 0xf2f6ff;
const DIM: u32 = 0xa4b6cd;
fn rgb(c: u32) -> u32 {
    (c >> 16) | ((c & 255) << 16) | (c & 0xff00)
}
struct Canvas {
    dc: HDC,
}
thread_local! {static UI_FACE:std::cell::RefCell<Option<LOGFONTW>>=const{std::cell::RefCell::new(None)};}
unsafe fn ui_font(height: i32, strong: bool) -> HFONT {
    let mut font = UI_FACE.with(|cell| {
        *cell.borrow_mut().get_or_insert_with(|| {
            let mut metrics: NONCLIENTMETRICSW = zeroed();
            metrics.cbSize = std::mem::size_of_val(&metrics) as u32;
            if SystemParametersInfoW(
                SPI_GETNONCLIENTMETRICS,
                metrics.cbSize,
                (&mut metrics as *mut NONCLIENTMETRICSW).cast(),
                0,
            ) != 0
            {
                metrics.lfMessageFont
            } else {
                let mut f: LOGFONTW = zeroed();
                GetObjectW(
                    GetStockObject(DEFAULT_GUI_FONT),
                    std::mem::size_of_val(&f) as i32,
                    (&mut f as *mut LOGFONTW).cast(),
                );
                f
            }
        })
    });
    font.lfHeight = -height;
    font.lfWidth = 0;
    if strong {
        font.lfWeight = font.lfWeight.max(600);
    }
    font.lfQuality = ANTIALIASED_QUALITY;
    CreateFontIndirectW(&font)
}
impl Canvas {
    unsafe fn rect(&self, x: i32, y: i32, width: i32, height: i32, color: u32, r: i32) {
        if r >= 10
            && width > 35
            && height >= 25
            && matches!(color, PANEL | LINE | MINT | 0x123337 | 0x1e393e)
        {
            live::glass(self.dc, x, y, width, height, r, color);
            return;
        }
        let b = CreateSolidBrush(rgb(color));
        let old = SelectObject(self.dc, b);
        let pen = SelectObject(self.dc, GetStockObject(NULL_PEN));
        RoundRect(self.dc, x, y, x + width + 1, y + height + 1, r, r);
        SelectObject(self.dc, old);
        SelectObject(self.dc, pen);
        DeleteObject(b);
    }
    unsafe fn glyph(&self, x: i32, y: i32, px: i32, color: u32, code: u16) {
        let font = CreateFontW(
            -px,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            1,
            0,
            0,
            5,
            0,
            w("Segoe MDL2 Assets").as_ptr(),
        );
        let old = SelectObject(self.dc, font);
        SetTextColor(self.dc, rgb(color));
        let mut r = RECT {
            left: x - 2,
            top: y - 2,
            right: x + px + 2,
            bottom: y + px + 2,
        };
        let mut ch = code;
        DrawTextW(
            self.dc,
            &mut ch,
            1,
            &mut r,
            DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
        );
        SelectObject(self.dc, old);
        DeleteObject(font);
    }
    unsafe fn text(&self, x: i32, y: i32, width: i32, h: i32, color: u32, t: &str, bold: bool) {
        let f = ui_font(h, bold);
        let old = SelectObject(self.dc, f);
        SetTextColor(self.dc, rgb(color));
        let mut r = RECT {
            left: x,
            top: y,
            right: x + width,
            bottom: y + h + 9,
        };
        let mut a = w(t);
        DrawTextW(
            self.dc,
            a.as_mut_ptr(),
            -1,
            &mut r,
            DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX | DT_VCENTER,
        );
        SelectObject(self.dc, old);
        DeleteObject(f);
    }
    unsafe fn button(&self, x: i32, y: i32, width: i32, label: &str, hot: bool, id: i32) {
        let (saved, level) = live::button_motion(self.dc, id);
        live::glass_at(
            self.dc,
            x,
            y,
            width,
            38,
            13,
            if hot { MINT } else { LINE },
            level,
        );
        if id == 117 && width >= 220 {
            self.text(x + 12, y + 6, 48, 15, FG, "Preset", true);
            self.rect(x + 65, y + 9, 1, 20, 0x678297, 0);
            self.text(x + 76, y + 7, 128, 14, FG, label, true);
            self.text(x + 206, y + 5, 20, 15, FG, "▾", true);
        } else if matches!(id, 117 | 150 | 151) {
            let offset = if width > 120 && id != 117 {
                self.text(
                    x + 11,
                    y + 6,
                    50,
                    15,
                    FG,
                    if id == 151 { "Codec" } else { "Speed" },
                    true,
                );
                self.rect(x + 62, y + 9, 1, 20, 0x678297, 0);
                72
            } else {
                12
            };
            self.text(x + offset, y + 7, width - offset - 20, 14, FG, label, true);
            self.text(x + width - 21, y + 5, 19, 15, FG, "▾", true);
        } else if id == 127 {
            self.text(x + 26, y + 6, width - 48, 16, BG, label, false);
            self.glyph(x + 146, y + 12, 14, BG, 0xe8a7);
        } else {
            self.text(
                x + 13,
                y + 6,
                width - 20,
                15,
                if hot { BG } else { FG },
                label,
                true,
            );
        }
        if saved != 0 {
            RestoreDC(self.dc, saved);
        }
        hit(x, y, width, 38, id)
    }
}
thread_local! {static HITS:std::cell::RefCell<Vec<(i32,i32,i32,i32,i32)>>=Default::default();}
fn hit(x: i32, y: i32, a: i32, b: i32, id: i32) {
    HITS.with(|m| m.borrow_mut().push((x, y, x + a, y + b, id)))
}
#[derive(PartialEq)]
struct Location{
    page:i32, settings:bool, folder:Option<String>, mode:u32, offset:usize,top:i32,
}
thread_local!{static HISTORY:std::cell::RefCell<Vec<Location>>=const{std::cell::RefCell::new(Vec::new())};}
impl Location{
    unsafe fn current()->Self{
        Self{page:PAGE,settings:PAGE==1&&live::SETTINGS,folder:if PAGE==10{library::folder_path()}else{None},mode:if PAGE==10{review::MODE.load(SeqCst)}else{0},offset:OFFSET,top:live::TOP}
    }
    unsafe fn remember(self){
        let now=Self::current();
        if (self.page,self.settings,&self.folder,self.mode)==(now.page,now.settings,&now.folder,now.mode){return}
        HISTORY.with(|s|{
            let mut history=s.borrow_mut();
            if history.len()==64{history.remove(0);}
            history.push(self);
        });
    }
}
unsafe fn navigate_back(h:HWND){
    if update::visible() || !EDIT.is_null(){return}
    cancel_hover(h);
    if library::PLAYING.load(SeqCst){let _=click(h,130);}
    else if PAGE==0 && montage::OPEN.load(SeqCst){montage::OPEN.store(false,SeqCst);}
    else if PAGE==10&&review::showing(){review::select(None);}
    else if let Some(loc)=HISTORY.with(|s|s.borrow_mut().pop()){
        let _=click(h,if loc.page==10{118}else if loc.page==11{168}else if loc.page==12{208}else{loc.page});
        if loc.page==10{library::restore(loc.folder);review::MODE.store(loc.mode,SeqCst);}
        live::SETTINGS=loc.settings;
        live::TOP=loc.top;
        OFFSET=loc.offset;
    }
    InvalidateRect(h,null(),0);
}
static mut PAGE: i32 = 0;
static mut OFFSET: usize = 0;
static mut EDIT: HWND = null_mut();
static mut FIELD: i32 = 0;
// MDL2 code points indexed by page, independent of the navigation order.
const NAV_ICONS: [u16; 13] = [
    0xe80f, 0xe768, 0xea37, 0xe8b7, 0xe81c, 0xea18, 0xe70f, 0xe8ab, 0xe713, 0xe946, 0xe8f1, 0xe713, 0xe8c6,
];
const TABS: [&str; 13] = [
    "Overview",
    "Convert",
    "Job queue",
    "Watch folders",
    "History",
    "Protection",
    "Studio",
    "Compare",
    "Settings",
    "Settings",
    "Library",
    "Settings",
    "Trim & Montage",
];
fn profile(o: &Opt) -> String {
    format!(
        "{}   /   {}   /   {} VMAF   /   {}",
        PROFILES[o.profile],
        CODECS[o.codec],
        o.quality,
        if o.recycle && o.retain > 0 {
            "Hold originals"
        } else if o.recycle {
            "Recycle originals"
        } else {
            "Keep originals"
        }
    )
}
fn done(j: &Job) -> bool {
    matches!(j.status.as_str(), "Saved" | "Replaced")
}
// The menu is pinned at the design width. A temporary opening is never persisted.
static PEEK: AtomicBool = AtomicBool::new(false);
const NAV: [usize; 11] = [0, 10, 12, 1, 2, 3, 4, 6, 7, 5, 8];
const COMPACT_WIDTH: i64 = 940;
fn narrow(px: i32, dpi: u32) -> bool {
    px as i64 * 96 < COMPACT_WIDTH * dpi.max(96) as i64
}
const LEAVE_TIMER: usize = 4;
const PAGE_TIMER: usize = 5;
const LEAVE_GRACE: Duration = Duration::from_millis(100);
const PAGE_DURATION: Duration = Duration::from_millis(190);

#[derive(Default)]
struct LeaveGrace(Option<Instant>);
impl LeaveGrace {
    fn leave(&mut self, now: Instant) -> bool {
        if self.0.is_some() {
            return false;
        }
        self.0 = Some(now);
        true
    }
    fn due(&self, now: Instant) -> bool {
        self.0.is_some_and(|t| now.duration_since(t) >= LEAVE_GRACE)
    }
    fn cancel(&mut self) -> bool {
        self.0.take().is_some()
    }
}
thread_local! {
    static LEAVE:std::cell::RefCell<LeaveGrace>=Default::default();
    static TRANSITION:std::cell::RefCell<Option<Transition>>=const{std::cell::RefCell::new(None)};
}
unsafe fn cancel_leave(h: HWND) {
    if LEAVE.with(|t| t.borrow_mut().cancel()) {
        KillTimer(h, LEAVE_TIMER);
    }
}
unsafe fn leave_menu(h: HWND) {
    cancel_hover(h);
    if PEEK.load(SeqCst)
        && LEAVE.with(|t| t.borrow_mut().leave(Instant::now()))
        && SetTimer(h, LEAVE_TIMER, LEAVE_GRACE.as_millis() as u32, None) == 0
    {
        dismiss_menu(h);
    }
}
#[test]
fn grace_resets_only_on_return() {
    let t = Instant::now();
    let mut g = LeaveGrace::default();
    assert!(g.leave(t));
    assert!(!g.leave(t + Duration::from_millis(50)));
    assert!(!g.due(t + Duration::from_millis(99)));
    assert!(g.due(t + Duration::from_millis(100)));
    assert!(g.cancel());
    assert!(!g.due(t + LEAVE_GRACE));
    assert!(g.leave(t + LEAVE_GRACE));
    assert!(!g.due(t + Duration::from_millis(150)));
}
fn page_ease(elapsed: Duration) -> f64 {
    let t = (elapsed.as_secs_f64() / PAGE_DURATION.as_secs_f64()).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
#[test]
fn page_transition_is_smooth() {
    assert_eq!(page_ease(Duration::ZERO), 0.);
    assert_eq!(page_ease(PAGE_DURATION / 2), 0.5);
    assert_eq!(page_ease(PAGE_DURATION * 2), 1.);
    for i in 1..=200 {
        assert!(page_ease(Duration::from_millis(i)) >= page_ease(Duration::from_millis(i - 1)));
    }
}
// Only the outgoing content area lives for the duration of the crossfade.
struct Transition {
    start: Instant,
    dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    left: i32,
    width: i32,
    height: i32,
}
impl Drop for Transition {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bmp);
            DeleteDC(self.dc);
        }
    }
}
unsafe fn stop_transition(h: HWND) {
    KillTimer(h, PAGE_TIMER);
    TRANSITION.with(|t| {
        t.borrow_mut().take();
    });
}
unsafe fn start_transition(h: HWND) {
    stop_transition(h);
    let mut enabled = 1i32;
    SystemParametersInfoW(
        SPI_GETCLIENTAREAANIMATION,
        0,
        (&mut enabled as *mut i32).cast(),
        0,
    );
    if enabled == 0 || !EDIT.is_null() || library::PLAYING.load(SeqCst) {
        return;
    }
    let mut rect = zeroed();
    GetClientRect(h, &mut rect);
    let v = View::window(h);
    let left = if PEEK.load(SeqCst) { 205 } else { v.side } * v.w / 1060;
    let (width, height) = (rect.right - left, rect.bottom - 87 * v.h / 690);
    if width <= 0 || height <= 0 {
        return;
    }
    let src = GetDC(h);
    if src.is_null() {
        return;
    }
    let dc = CreateCompatibleDC(src);
    let bmp = CreateCompatibleBitmap(src, width, height);
    if dc.is_null() || bmp.is_null() {
        ReleaseDC(h, src);
        if !dc.is_null() {
            DeleteDC(dc);
        }
        if !bmp.is_null() {
            DeleteObject(bmp);
        }
        return;
    }
    let old = SelectObject(dc, bmp);
    let copied = BitBlt(dc, 0, 0, width, height, src, left, 0, SRCCOPY);
    ReleaseDC(h, src);
    let frame = Transition {
        start: Instant::now(),
        dc,
        bmp,
        old,
        left,
        width,
        height,
    };
    if copied != 0 && SetTimer(h, PAGE_TIMER, 15, None) != 0 {
        TRANSITION.with(|t| *t.borrow_mut() = Some(frame));
    }
}
unsafe fn blend_page(mem: HDC, v: View) {
    TRANSITION.with(|slot| {
        let current = slot.borrow();
        let Some(frame) = current.as_ref() else {
            return;
        };
        let amount = page_ease(frame.start.elapsed());
        if amount >= 1. {
            return;
        }
        let saved = SaveDC(mem);
        SetMapMode(mem, MM_TEXT);
        SetViewportOrgEx(mem, 0, 0, null_mut());
        let (x, w, h) = (frame.left, frame.width, frame.height);
        let rise = ((1. - amount) * 12. * v.h as f64 / 690.).round() as i32;
        if rise > 0 {
            BitBlt(mem, x, rise, w, h - rise, mem, x, 0, SRCCOPY);
        }
        GdiAlphaBlend(
            mem,
            x,
            0,
            w,
            h,
            frame.dc,
            0,
            0,
            w,
            h,
            BLENDFUNCTION {
                BlendOp: 0,
                BlendFlags: 0,
                SourceConstantAlpha: ((1. - amount) * 255.).round() as u8,
                AlphaFormat: 0,
            },
        );
        RestoreDC(mem, saved);
    });
}
const SLIDE_TIMER: usize = 3;
#[derive(Clone, Copy)]
struct Slide {
    start: Instant,
    from: f64,
    to: f64,
}
impl Slide {
    fn at(self, elapsed: f64) -> f64 {
        let t = (elapsed / 0.20).clamp(0., 1.);
        self.from + (self.to - self.from) * (t * t * (3. - 2. * t))
    }
}
thread_local! {static SLIDE:std::cell::Cell<Option<Slide>>=const{std::cell::Cell::new(None)};}
fn progress() -> f64 {
    SLIDE.with(|cell| {
        cell.get()
            .map_or(if PEEK.load(SeqCst) { 1. } else { 0. }, |a| {
                a.at(a.start.elapsed().as_secs_f64())
            })
    })
}
unsafe fn stop_slide(h: HWND) {
    KillTimer(h, SLIDE_TIMER);
    SLIDE.with(|s| s.set(None));
}
unsafe fn animate_menu(h: HWND, opened: bool) {
    let from = progress();
    PEEK.store(opened, SeqCst);
    let mut enabled = 1i32;
    SystemParametersInfoW(
        SPI_GETCLIENTAREAANIMATION,
        0,
        (&mut enabled as *mut i32).cast(),
        0,
    );
    if enabled != 0 && SetTimer(h, SLIDE_TIMER, 15, None) != 0 {
        SLIDE.with(|s| {
            s.set(Some(Slide {
                start: Instant::now(),
                from,
                to: if opened { 1. } else { 0. },
            }))
        });
    } else {
        stop_slide(h);
    }
    InvalidateRect(h, null(), 0);
}
#[test]
fn slide_is_reversible() {
    let mut a = Slide {
        start: Instant::now(),
        from: 0.,
        to: 1.,
    };
    assert_eq!(a.at(0.), 0.);
    assert_eq!(a.at(0.1), 0.5);
    assert_eq!(a.at(0.22), 1.);
    a.from = a.at(0.1);
    a.to = 0.;
    assert_eq!(a.at(0.), 0.5);
    assert_eq!(a.at(0.2), 0.);
}
const MENU_DELAY: u32 = 250;
const MENU_TIMER: usize = 2;
static MENU_ARMED: AtomicBool = AtomicBool::new(false);
unsafe fn cancel_hover(h: HWND) {
    if MENU_ARMED.swap(false, SeqCst) {
        KillTimer(h, MENU_TIMER);
    }
}
unsafe fn dismiss_menu(h: HWND) {
    cancel_leave(h);
    cancel_hover(h);
    if PEEK.load(SeqCst) {
        animate_menu(h, false);
        live::HOVER = -1;
        library::resize(h);
        position_editor(h);
        InvalidateRect(h, null(), 0);
    }
}
#[test]
fn responsive_menu() {
    for dpi in [96, 120, 144, 192] {
        let breakpoint = (940 * dpi / 96) as i32;
        assert!(!narrow((1042 * dpi / 96) as i32, dpi));
        assert!(!narrow(breakpoint, dpi));
        assert!(narrow(breakpoint - 1, dpi));
    }
    let mut tabs = NAV;
    tabs.sort();
    assert_eq!(tabs, [0, 1, 2, 3, 4, 5, 6, 7, 8, 10, 12]);
    assert_eq!(TABS[NAV[1]], "Library");
    assert_eq!(TABS[NAV[10]], "Settings");
}
#[derive(Clone, Copy)]
struct View {
    w: i32,
    h: i32,
    x: i32,
    y: i32,
    extra: i32,
    tall: i32,
    left: i32,
    top: i32,
    side: i32,
    full_height: i32,
}
impl View {
    fn fit(width: i32, height: i32, dpi: u32, collapsed: bool, fluid: bool) -> Self {
        let side = if collapsed { 58 } else { 205 };
        let base = 855 + side;
        let scale = (width as f64 / base as f64)
            .min(height as f64 / 690.)
            .min(dpi as f64 / 96.)
            .max(0.01);
        let w = (1060. * scale).round() as i32;
        let h = (690. * scale).round() as i32;
        let spare = (width * 1060 / w - base).max(0);
        let vertical = (height * 690 / h - 690).max(0);
        let left = 205 - side - if fluid { 0 } else { spare / 2 };
        let top = if fluid { 0 } else { -vertical / 2 };
        Self {
            w,
            h,
            x: -left * w / 1060,
            y: -top * h / 690,
            left,
            top,
            side,
            full_height: 690 + vertical,
            extra: if fluid { spare } else { 0 },
            tall: if fluid { vertical } else { 0 },
        }
    }
    unsafe fn window(hwnd: HWND) -> Self {
        let mut r = zeroed();
        GetClientRect(hwnd, &mut r);
        Self::fit(
            r.right,
            r.bottom,
            GetDpiForWindow(hwnd).max(96),
            narrow(r.right, GetDpiForWindow(hwnd)),
            matches!(PAGE, 0 | 2 | 10) || (PAGE == 1 && !live::SETTINGS),
        )
    }
    fn local(self, x: i32, y: i32) -> (i32, i32) {
        (
            ((x - self.x) * 1060).div_euclid(self.w),
            ((y - self.y) * 690).div_euclid(self.h),
        )
    }
}
#[test]
fn scaled_input() {
    for (w, h) in [
        (820, 540),
        (1060, 690),
        (3840, 2054),
        (900, 1200),
        (3440, 1440),
    ] {
        for compact in [false, true] {
            for fluid in [false, true] {
                let v = View::fit(w, h, 144, compact, fluid);
                let (l, t) = v.local(0, 0);
                let (r, b) = v.local(w, h);
                assert!((l - v.left).abs() <= 1 && (t - v.top).abs() <= 1);
                assert!(r >= 1025 + v.extra && b >= 675 + v.tall);
                assert!(v.w <= 1590);
            }
        }
    }
}
static mut EDIT_FONT: HFONT = null_mut();
unsafe fn position_editor(h: HWND) {
    if EDIT.is_null() {
        return;
    }
    let (x, y, width) = editor_bounds(FIELD);
    let v = View::window(h);
    MoveWindow(
        EDIT,
        v.x + x * v.w / 1060,
        v.y + y * v.h / 690,
        width * v.w / 1060,
        (if FIELD==166 {198}else{32}) * v.h / 690,
        1,
    );
    let font = ui_font(((if FIELD==166 {15}else{17}) * v.h / 690).max(10), false);
    if !font.is_null() {
        SendMessageW(EDIT, WM_SETFONT, font as usize, 1);
        if !EDIT_FONT.is_null() {
            DeleteObject(EDIT_FONT);
        }
        EDIT_FONT = font;
    }
}
unsafe fn paint(h: HWND) {
    live::begin_hover(h);
    HITS.with(|m| m.borrow_mut().clear());
    let mut ps = zeroed();
    let dc = BeginPaint(h, &mut ps);
    let mem = CreateCompatibleDC(dc);
    let mut client: RECT = zeroed();
    GetClientRect(h, &mut client);
    let (cw, ch) = (client.right.max(1), client.bottom.max(1));
    let v = View::window(h);
    let bmp = CreateCompatibleBitmap(dc, cw, ch);
    let old = SelectObject(mem, bmp);
    let saved = SaveDC(mem);
    live::gradient(mem, 0, 0, cw, ch, 0x152e40, 0x101320, true);
    SetMapMode(mem, MM_ANISOTROPIC);
    SetWindowExtEx(mem, 1060, 690, null_mut());
    SetViewportExtEx(mem, v.w, v.h, null_mut());
    SetViewportOrgEx(mem, v.x, v.y, null_mut());
    SetBkMode(mem, TRANSPARENT as _);
    let c = Canvas { dc: mem };
    let s = state().lock().unwrap();
    let d = &s.d;
    let o = &d.opt;
    live::clear_requests();
    let pending = d.jobs.iter().filter(|j| j.status == "Queued").count();
    let (sx, sy, sw, sh) = (v.left, v.top, v.side, v.full_height);
    let (dx, dy) = (v.extra, v.tall);
    c.text(238, 20, 365+dx, 30, FG, if PAGE==0&&montage::OPEN.load(SeqCst){"Montage"}else{TABS[PAGE as usize]}, true);
    if PAGE==10 && !library::PLAYING.load(SeqCst) && review::MODE.load(SeqCst)==0 {
        c.text(380,32,300+dx,16,MINT,&library::folder_name(),true);
    }
    c.text(
        239,
        64,
        795,
        14,
        DIM,
        [
            if montage::OPEN.load(SeqCst){"Choose a game and event type. Export creates a separate file."}else{"Game filters affect stats and picks. Size savings compare file sizes, including trimmed copies."},
            if live::SETTINGS{"Presets update the batch. Other settings default to new jobs."}else{"Live source preview and encoding progress. Verification follows encoding."},
            "Conversions and local clip reviews. Clear waiting only removes waiting conversions.",
            "Changes apply to waiting conversions and new clips from this folder.",
            "Select an entry for verification results and comparison scores.",
            "Automatic pauses apply to manual and watched jobs.","Performance, recovery and library tools. Click a tile to change its setting or run a tool.","Original on the left, export on the right. Drag the divider to inspect the same frame.","Advanced controls apply to new jobs. Enter zero to disable a numeric override.","Version, software updates and Windows integration.",
            if library::PLAYING.load(SeqCst)&&library::trimming(){""}else if library::PLAYING.load(SeqCst){"Hover to preview   •   Gold marks show events   •   Click video to pause   •   Double-click to skip 5s"}else if review::MODE.load(SeqCst)!=0 {""}else{"Open or drop a local video to play it here with VLC."},
            "Configure local clip analysis. Game protection and manual pause always take priority.",
            "Trim, speed up quiet parts or combine highlights. Originals stay in place.",
        ][PAGE as usize],
        false,
    );
    if matches!(PAGE,8|9|11) {
        for (x,id,title,page) in [(550,8,"Encoding",8),(713,168,"AI review",11),(876,9,"About",9)] {
            c.button(x,24,149,title,PAGE==page,id);
        }
    }
    if PAGE == 1 {
        if live::SETTINGS {
            c.button(453 + dx, 24, 157, "Clip Review", false, 158);
            c.button(622 + dx, 24, 155, "RAM settings", false, 48);
        }
        c.button(790 + dx, 24, 99, "Live", !live::SETTINGS, 113);
        c.button(899 + dx, 24, 127, "Settings", live::SETTINGS, 115);
    }
    if PAGE==2 || (PAGE==10 && (1..=3).contains(&review::MODE.load(SeqCst)) && !review::showing() && !library::PLAYING.load(SeqCst)) {
        review::override_button(&c,if PAGE==2 {764+dx}else{429+dx},24,d);
    }
    if PAGE == 10 && !library::PLAYING.load(SeqCst) {
        if review::MODE.load(SeqCst)==0 {c.button(700+dx,24,138,"Montage",false,207);}
        c.button(850 + dx, 24, 174, "Open video", true, 152);
    }
    if PAGE == 10 && library::PLAYING.load(SeqCst) {
        library::draw(&c, v)
    } else if PAGE==10 && review::showing(){
        review::draw_detail(&c,d,v)
    } else if PAGE == 2 || PAGE == 10 {
        live::queue_page(&c, &s, v)
    } else if PAGE==12 {
        trim::page(&c,d)
    } else if PAGE == 11 {
        review::preferences(&c,d,!EDIT.is_null() && FIELD==166)
    } else if PAGE == 9 {
        update::draw(&c)
    } else if PAGE == 1 && !live::SETTINGS {
        live::convert(&c, &s, v)
    } else if PAGE == 8 {
        studio::advanced(&c, d)
    } else if PAGE >= 6 {
        studio::draw(&c, d)
    } else if PAGE == 0 {
        if montage::OPEN.load(SeqCst){montage::draw(&c,d,v)}else{
            c.button(605+dx,23,115,"Actions  ▾",false,187);
            c.button(730+dx,23,130,"Montage",false,180);
            c.button(871 + dx, 23, 154, "+   New batch", true, 115);
            live::chart(&c, h, d);
            montage::home_row(&c,d,v);
        }
    } else if PAGE == 1 {
        let labels = [
            "Preset",
            if d.encoders == 0 {
                "Video codec  /  GPU via Studio"
            } else {
                "Video codec"
            },
            if o.crf > 0 {
                "Quality override"
            } else {
                "Video rate  /  kbps"
            },
            "Minimum VMAF",
            "Audio codec",
            "Audio rate  /  kbps",
            "Encoder speed",
            "Minimum savings",
            "Color depth",
            "Samples per clip",
            "Subfolders",
            "After verification",
        ];
        let values = [
            PROFILES[o.profile].into(),
            CODECS[o.codec].into(),
            if o.crf > 0 {
                format!("CRF / CQ {}", o.crf)
            } else {
                o.rate.to_string()
            },
            o.quality.to_string(),
            AUDIO[o.audio].into(),
            o.arate.to_string(),
            SPEEDS[o.speed].into(),
            format!("{}%", o.min),
            format!("{} bit", o.depth),
            o.samples.to_string(),
            if o.recursive { "Include" } else { "Skip" }.into(),
            if o.recycle && o.retain > 0 {
                "Hold original"
            } else if o.recycle {
                "Recycle original"
            } else {
                "Keep original"
            }
            .into(),
        ];
        for i in 0..12 {
            let x = 238 + (i % 3) * 266;
            let y = 105 + i / 3 * 87;
            c.rect(x, y, 255, 76, PANEL, 16);
            c.text(x + 16, y + 7, 223, 13, DIM, labels[i as usize], false);
            c.text(
                x + 16,
                y + 31,
                224,
                18,
                if i == 11 && o.recycle { 0xffad82 } else { MINT },
                &values[i as usize],
                true,
            );
            hit(x, y, 255, 76, 20 + i)
        }
        c.text(
            238,
            460,
            791,
            14,
            DIM,
            "Run Studio → Hardware benchmark to unlock GPU encoders for this color depth.",
            false,
        );
        c.text(
            238,
            485,
            791,
            14,
            DIM,
            "Preset changes restart the active encode and update queued videos. Watch rules stay unchanged.",
            false,
        );
        c.button(238, 538, 143, "Add videos", true, 10);
        c.button(392, 538, 142, "Add folder", false, 11);
        c.button(545, 538, 155, "Analyze only", false, 12);
        c.button(711, 538, 120, "Audio only", false, 13);
        let n = d.jobs.iter().filter(|j| needs_preset(j, o)).count();
        if n > 0 {
            c.button(842, 538, 183, &format!("Apply to queue ({n})"), true, 116);
        } else {
            c.text(
                848,
                544,
                177,
                14,
                MINT,
                if d.jobs
                    .iter()
                    .any(|j| j.action == "Convert" && j.status == "Queued")
                {
                    "Queue matches preset"
                } else {
                    "No waiting videos"
                },
                true,
            );
        }
    } else if PAGE == 5 {
        for (i, (title, val)) in [
            ("CPU limit", format!("{}%", d.cpu)),
            ("GPU limit", format!("{}%", d.gpu)),
            ("Idle before start", format!("{} min", d.idle)),
        ]
        .iter()
        .enumerate()
        {
            let x = 238 + i as i32 * 266;
            c.rect(x, 109, 255, 80, PANEL, 16);
            c.text(x + 16, 117, 220, 14, DIM, title, false);
            c.text(x + 16, 141, 220, 19, MINT, val, true);
            hit(x, 109, 255, 80, 40 + i as i32);
        }
        c.rect(238, 202, 787, 78, PANEL, 16);
        c.text(
            255,
            209,
            750,
            14,
            DIM,
            "Pause while these processes run   /   comma separated",
            false,
        );
        c.text(255, 235, 750, 16, MINT, &d.block, true);
        hit(238, 202, 787, 78, 43);
        c.rect(238, 294, 787, 176, PANEL, 18);
        c.text(256, 306, 305, 18, FG, "Memory usage", true);
        let used = RESIDENT.load(SeqCst);
        let target = BUDGET.load(SeqCst);
        let usage = if target > 0 {
            format!("{used} MB in use   /   {target} MB soft limit")
        } else {
            format!("{used} MB in use   /   Automatic")
        };
        c.text(
            596,
            308,
            406,
            14,
            if HIGH_RAM.load(SeqCst) {
                0xffbe79
            } else {
                MINT
            },
            &usage,
            true,
        );
        c.button(256, 346, 180, "Automatic", d.ram_mb == 0, 46);
        c.button(448, 346, 205, "Memory efficient", d.ram_mb == 1, 47);
        let custom = if d.ram_mb > 1 {
            format!("Custom   /   {} MB", d.ram_mb)
        } else {
            "Custom MB".into()
        };
        c.button(665, 346, 338, &custom, d.ram_mb > 1, 44);
        c.text(256,392,752,14,FG,"Includes BitWise and its media workers. Select Custom to enter a target in MB (256 or more).",false);
        c.text(256,418,752,14,DIM,"Limits cache and encoder threads. Active jobs can exceed the target. New encodes use the change.",false);
        c.text(239,483,788,15,FG,"Also pauses on battery and in fullscreen apps. Close or minimize to keep monitoring in the tray.",false);
        c.button(239, 536, 195, "Open local data", false, 45);
        c.button(450, 536, 190, "Windows startup", false, 125);
        c.button(655, 536, 235, "Clip Review & local AI", false, 158);
    } else {
        let rules = PAGE == 3;
        let history = PAGE == 4;
        if rules {
            c.button(238, 106, 175, "+   Watch folder", true, 14);
            c.text(
                425,
                111,
                596,
                14,
                MINT,
                "Preset, codec and speed changes leave the running clip alone.",
                true,
            )
        } else if history {
            c.button(238, 106, 172, "Export results", false, 15);
            c.button(424, 106, 160, "Recycle Bin", false, 16);
            c.button(597, 106, 182, "Exact duplicates", false, 17)
        } else {
            c.button(238, 106, 167, "+   Add videos", true, 10);
            c.button(418, 106, 166, "Clear waiting", false, 18)
        }
        let list: Vec<_> = d
            .jobs
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, j)| history || matches!(j.status.as_str(), "Queued" | "Running"))
            .collect();
        let len = if rules { d.rules.len() } else { list.len() };
        if OFFSET >= len {
            OFFSET = 0
        }
        if len == 0 {
            c.rect(238, 170, 785, 132, PANEL, 22);
            c.text(
                261,
                211,
                741,
                19,
                FG,
                if rules {
                    "No folders monitored"
                } else if history {
                    "Your completed jobs will appear here"
                } else {
                    "The queue is empty"
                },
                true,
            );
        }
        let counts = if rules { folder_counts(d) } else { Vec::new() };
        for i in OFFSET..len.min(OFFSET + 6) {
            let y = 160 + (i - OFFSET) as i32 * 63;
            c.rect(238, y, 787, 56, PANEL, 12);
            if rules {
                let r = &d.rules[i];
                c.text(252, y + 1, 196, 15, FG, &name(&r.path), true);
                c.text(
                    252,
                    y + 25,
                    87,
                    13,
                    if counts[i] > 0 { MINT } else { DIM },
                    &format!("{} waiting", counts[i]),
                    true,
                );
                c.rect(346,y+26,104,26,0x183745,10);
                c.text(358,y+27,92,14,MINT,"Review ▾",true);
                hit(346,y+26,104,26,9_000_000+i as i32);
                c.button(
                    456,
                    y + 8,
                    151,
                    &format!("{}  ▾", PROFILES[r.opt.profile]),
                    false,
                    5000 + i as i32,
                );
                let label = if r.opt.codec == 0 {
                    "Smart"
                } else if av1_mode(r.opt.codec) {
                    "AV1"
                } else {
                    "H.265"
                };
                c.button(
                    614,
                    y + 8,
                    92,
                    &format!("{}  ▾", label),
                    false,
                    5_000_000 + i as i32,
                );
                c.button(
                    713,
                    y + 8,
                    108,
                    &format!("{}  ▾", SPEEDS[r.opt.speed]),
                    false,
                    4_000_000 + i as i32,
                );
                c.button(
                    828,
                    y + 8,
                    86,
                    if r.enabled { "Pause" } else { "Enable" },
                    false,
                    10000 + i as i32,
                );
                c.button(921, y + 8, 94, "Remove", false, 20000 + i as i32)
            } else {
                let (k, j) = list[i];
                c.text(252, y + 2, 484, 15, FG, &name(&j.path), true);
                c.text(
                    252,
                    y + 25,
                    484,
                    13,
                    DIM,
                    &format!(
                        "{}    {}    {}    {}",
                        j.action,
                        j.codec,
                        if j.score > 0. {
                            format!("{:.2} VMAF", j.score)
                        } else {
                            String::new()
                        },
                        if done(j) {
                            format!("{} → {}", size(j.before), size(j.after))
                        } else {
                            String::new()
                        }
                    ),
                    false,
                );
                c.text(850, y + 14, 155, 15, MINT, &j.status, true);
                hit(238, y, 787, 56, 30000 + k as i32);
                if history && library::included(j) {
                    c.button(747, y + 9, 88, "Play", false, 1_000_000 + k as i32);
                }
            }
        }
        c.button(238, 551, 110, "Previous", false, 60);
        c.button(360, 551, 94, "Next", false, 61);
        c.text(483, 558, 410, 14, DIM, &format!("{len} entries"), false);
    }
    blend_page(mem, v);
    let inset = 205 - v.left - v.side;
    let (dx, dy) = (dx + inset, dy - v.top);
    c.rect(238 - inset, 609 + dy, 787 + dx + inset, 66, PANEL, 19);
    let label = if !s.error.is_empty() {
        s.error.clone()
    } else if PAUSE.load(SeqCst) {
        "Paused".into()
    } else if s.reviewing.is_some() && !review_held(&s) {
        s.stage.clone()
    } else if !s.hold.is_empty() {
        format!("On hold   /   {}", s.hold)
    } else if s.active.is_some() || studio::TASK.load(SeqCst) {
        s.stage.clone()
    } else {
        "Ready   /   Game protection active".into()
    };
    let speed_width = if PAGE != 1 || s.active.is_some_and(|i| d.jobs[i].action != "Convert") {
        0
    } else if dx + inset >= 185 {
        185
    } else {
        127
    };
    let (codec_width, preset_width) = match speed_width {
        0 => (0, 228),
        185 => (166, 228),
        _ => (106, 158),
    };
    let shift = speed_width + codec_width + preset_width - 228;
    c.text(
        254 - inset,
        615 + dy,
        298 + dx + inset - shift,
        15,
        MINT,
        &label,
        true,
    );
    c.text(
        254 - inset,
        640 + dy,
        298 + dx + inset - shift,
        13,
        DIM,
        &s.active.map(|i| name(&d.jobs[i].path)).unwrap_or(format!(
            "{pending} waiting   /   {} monitored folders",
            d.rules.iter().filter(|r| r.enabled).count()
        )),
        false,
    );
    c.button(
        565 + dx - shift,
        623 + dy,
        preset_width,
        PROFILES[o.profile],
        false,
        117,
    );
    if speed_width > 0 {
        let codec = s.active.map_or(o.codec, |i| d.jobs[i].opt.codec);
        c.button(
            805 + dx - speed_width - codec_width,
            623 + dy,
            codec_width - 12,
            CODECS[codec_family(codec)],
            false,
            151,
        );
        let speed = s.active.map_or(o.speed, |i| d.jobs[i].opt.speed);
        c.button(
            805 + dx - speed_width,
            623 + dy,
            speed_width - 12,
            SPEEDS[speed],
            false,
            150,
        );
    }

    c.button(
        805 + dx,
        623 + dy,
        105,
        if PAUSE.load(SeqCst) {
            "Resume"
        } else {
            "Pause"
        },
        false,
        50,
    );
    c.button(921 + dx, 623 + dy, 91, "Skip", false, 51);
    let (processing,detail,review_pct)=review::sidebar(&s,pending);
    drop(s);
    let rail = sw == 58;
    let amount = if rail { progress() } else { 1. };
    let overlay = rail && (amount > 0. || PEEK.load(SeqCst));
    let shift = if overlay {
        ((1. - amount) * 56.).round() as i32
    } else {
        0
    };
    // Copy just the part of the workspace behind the sliding panel.
    let mut backdrop = None;
    if overlay && amount < 1. {
        let start = 58 * v.w / 1060;
        let width = (147 + shift) * v.w / 1060 + 2;
        let bg = CreateCompatibleDC(dc);
        let snapshot = CreateCompatibleBitmap(dc, width, ch);
        if !bg.is_null() && !snapshot.is_null() {
            let prev = SelectObject(bg, snapshot);
            let saved = SaveDC(mem);
            SetMapMode(mem, MM_TEXT);
            SetViewportOrgEx(mem, 0, 0, null_mut());
            BitBlt(bg, 0, 0, width, ch, mem, start, 0, SRCCOPY);
            RestoreDC(mem, saved);
            backdrop = Some((bg, snapshot, prev, start, width));
        } else {
            if !bg.is_null() {
                DeleteDC(bg);
            }
            if !snapshot.is_null() {
                DeleteObject(snapshot);
            }
        }
    }
    let sw = if overlay { 205 + shift } else { sw };
    if overlay {
        // Keep all underlying content in place and prevent clicks through the menu.
        HITS.with(|hits| {
            let mut hits = hits.borrow_mut();
            for r in hits.iter_mut() {
                r.0 = r.0.max(sx + sw)
            }
            hits.retain(|r| r.2 > r.0);
        });
    }
    let small = sw < 100;
    live::gradient(
        c.dc,
        sx - 2,
        sy - 2,
        sw + 2,
        sh + 4,
        0x152539,
        0x0c1422,
        true,
    );
    c.rect(sx + sw - 1, sy, 1, sh, 0x314154, 0);
    if !small {
        for i in 0..3 {
            c.rect(sx + 18 + i * 8, sy + 36 - i * 6, 5, 12 + i * 12, MINT, 5)
        }
        c.text(sx + 49 + shift, sy + 20, 110, 22, FG, "BitWise", true);
        c.text(sx + 50 + shift, sy + 48, 104, 11, MINT, "V I D E O", true);
        if !rail {
            c.text(
                sx + 20,
                sy + sh - 110,
                163,
                12,
                live::blend(DIM, MINT, live::amount(145)),
                &processing,
                true,
            );
            c.text(
                sx + 20,
                sy + sh - 87,
                165,
                14,
                live::blend(FG, MINT, live::amount(145)),
                &detail,
                false,
            );
            if let Some(p)=review_pct {
                c.rect(sx+20,sy+sh-65,164,3,LINE,3);
                if p>0 {c.rect(sx+20,sy+sh-65,164*p as i32/100,3,MINT,3);}
            }
            hit(sx + 12, sy + sh - 113, 178, 52, 145);
        }
        let footer = sx + if rail { 60 + shift } else { 20 };
        c.text(
            footer,
            sy + sh - 60,
            170,
            12,
            DIM,
            concat!("BitWise Video   /   ", env!("CARGO_PKG_VERSION")),
            false,
        );
        c.text(
            footer,
            sy + sh - 37,
            170,
            12,
            live::blend(MINT, FG, live::amount(144)),
            "by PlasticBuild",
            true,
        );
        hit(footer, sy + sh - 40, 108, 28, 144);
    }
    if small {
        for i in 0..3 {
            c.rect(sx + 18 + i * 8, sy + 36 - i * 6, 5, 12 + i * 12, MINT, 5)
        }
    }
    if rail {
        if overlay {
            c.text(sx + 56 + shift, sy + 81, 138, 15, DIM, "Hide menu", false);
        }
        // Keycap and disclosure arrow share the full click target.
        let (motion, level) = live::button_motion(c.dc, 140);
        live::glass_at(c.dc, sx + 7, sy + 77, 44, 35, 11, LINE, level);
        c.rect(sx + 11, sy + 83, 25, 24, 0x0b1626, 6);
        c.rect(sx + 11, sy + 82, 25, 22, 0x435873, 6);
        c.text(sx + 16, sy + 82, 21, 12, FG, "F9", true);
        c.glyph(
            sx + 37,
            sy + 89,
            10,
            MINT,
            if overlay { 0xe76b } else { 0xe76c },
        );
        if motion != 0 {
            RestoreDC(c.dc, motion);
        }
        hit(sx + 7, sy + 77, if overlay { 185 } else { 44 }, 35, 140);
    }
    for (row, &i) in NAV.iter().enumerate() {
        let y = sy
            + if rail {
                122 + row as i32 * 45
            } else {
                87 + row as i32 * 45
            };
        let on = PAGE == i as i32 || i==8 && matches!(PAGE,9|11);
        let id = if i == 10 { 118 } else if i==12 {208} else { i as i32 };
        let over = live::amount(id);
        if on {
            c.rect(sx + 6, y, sw - 12, 42, 0x1e393e, 14);
        } else if over > 0. {
            let bg = live::blend(0x152539, 0x0c1422, (y - sy) as f64 / sh as f64);
            c.rect(sx + 6, y, sw - 12, 42, live::blend(bg, 0x304860, over), 14);
        }
        if on {
            c.rect(sx + 6, y + 10, 3, 22, MINT, 3)
        }
        c.glyph(
            sx + 20,
            y + 12,
            18,
            if on { MINT } else { live::blend(DIM, FG, over) },
            NAV_ICONS[i],
        );
        if !small {
            c.text(
                sx + 51 + shift,
                y + 8,
                145,
                16,
                if on { MINT } else { FG },
                TABS[i],
                on,
            );
        }
        hit(sx + 6, y, sw - 12, 42, id);
    }
    hit(sx + 6, sy + 12, sw - 12, 58, 143);
    update::prompt(&c, v);
    live::lift(&c, h);
    if let Some((bg, snapshot, prev, start, width)) = backdrop {
        let saved = SaveDC(mem);
        SetMapMode(mem, MM_TEXT);
        SetViewportOrgEx(mem, 0, 0, null_mut());
        GdiAlphaBlend(
            mem,
            start,
            0,
            width,
            ch,
            bg,
            0,
            0,
            width,
            ch,
            BLENDFUNCTION {
                BlendOp: 0,
                BlendFlags: 0,
                SourceConstantAlpha: ((1. - amount) * 255.).round() as u8,
                AlphaFormat: 0,
            },
        );
        RestoreDC(mem, saved);
        SelectObject(bg, prev);
        DeleteObject(snapshot);
        DeleteDC(bg);
    }
    RestoreDC(mem, saved);
    if cfg!(debug_assertions) && std::env::args().any(|x| x == "--render") {
        SelectObject(mem, old);
        let mut info: BITMAPINFO = zeroed();
        info.bmiHeader.biSize = 40;
        info.bmiHeader.biWidth = cw;
        info.bmiHeader.biHeight = ch;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        let mut pix = vec![0u8; (cw * ch * 4) as usize];
        GetDIBits(
            mem,
            bmp,
            0,
            ch as u32,
            pix.as_mut_ptr() as _,
            &mut info,
            DIB_RGB_COLORS,
        );
        let mut b = b"BM".to_vec();
        b.extend((54 + pix.len() as u32).to_le_bytes());
        b.extend(0u32.to_le_bytes());
        b.extend(54u32.to_le_bytes());
        b.extend(std::slice::from_raw_parts(
            &info as *const _ as *const u8,
            40,
        ));
        b.extend(pix);
        let _ = fs::write(format!("page{}.bmp", PAGE as i32), b);
        SelectObject(mem, bmp);
    }
    BitBlt(dc, 0, 0, cw, ch, mem, 0, 0, SRCCOPY);
    SelectObject(mem, old);
    DeleteObject(bmp);
    DeleteDC(mem);
    EndPaint(h, &ps);
}

unsafe fn msg(h: HWND, t: &str, q: bool) -> bool {
    MessageBoxW(
        h,
        w(t).as_ptr(),
        w("BitWise Video").as_ptr(),
        if q {
            MB_YESNO | MB_DEFBUTTON2 | MB_ICONQUESTION
        } else {
            MB_OK | MB_ICONINFORMATION
        },
    ) == IDYES
}
unsafe fn pick(h: HWND, folder: bool) -> R<Vec<String>> {
    pick_named(h,folder,None)
}
unsafe fn pick_named(h:HWND,folder:bool,title:Option<&str>)->R<Vec<String>> {
    use windows::Win32::{System::Com::*, UI::Shell::*};
    let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
    if let Some(label)=title{dialog.SetTitle(windows::core::PCWSTR(w(label).as_ptr()))?;}
    dialog.SetOptions(
        FOS_FORCEFILESYSTEM
            | FOS_FILEMUSTEXIST
            | if folder {
                FOS_PICKFOLDERS
            } else if title.is_some() {FOS_PATHMUSTEXIST} else {
                FOS_ALLOWMULTISELECT
            },
    )?;
    if dialog.Show(windows::Win32::Foundation::HWND(h)).is_err() {
        return Ok(vec![]);
    }
    let items = dialog.GetResults()?;
    let mut paths = vec![];
    for i in 0..items.GetCount()? {
        let p = items.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH)?;
        paths.push(p.to_string()?);
        CoTaskMemFree(Some(p.0 as _));
    }
    Ok(paths)
}
unsafe fn edit(h: HWND, id: i32, val: &str) {
    FIELD = id;
    create_editor(h, val);
}
fn editor_bounds(id: i32) -> (i32, i32, i32) {
    if id==166 {(258,305,747)} else if id >= 90 {
        (248, 144 + (id - 90) * 86, 710)
    } else if id < 40 {
        (248 + ((id - 20) % 3) * 266, 132 + ((id - 20) / 3) * 87, 232)
    } else {
        match id {
            43 => (250, 234, 754),
            44 => (667, 348, 332),
            _ => (249 + (id - 40) * 266, 140, 228),
        }
    }
}
unsafe fn create_editor(h: HWND, val: &str) {
    let (x, y, width) = editor_bounds(FIELD);
    EDIT = CreateWindowExW(
        WS_EX_CLIENTEDGE,
        w("EDIT").as_ptr(),
        w(val).as_ptr(),
        WS_CHILD | WS_VISIBLE | if FIELD==166 {WS_VSCROLL | (ES_MULTILINE|ES_AUTOVSCROLL|ES_WANTRETURN) as u32} else {ES_AUTOHSCROLL as u32},
        x,
        y,
        width,
        32,
        h,
        null_mut(),
        null_mut(),
        null(),
    );
    position_editor(h);
    SetFocus(EDIT);
    if FIELD==166 { SendMessageW(EDIT,0xc5,1600,0); } else { SendMessageW(EDIT, 0xb1, 0, -1); }
}
unsafe fn apply(h: HWND, cancel: bool) {
    let mut text = [0; 1602];
    GetWindowTextW(EDIT, text.as_mut_ptr(), text.len() as i32);
    if FIELD==166 && !cancel {
        if let Err(e)=review::save_prompt(&str16(&text)) {
            msg(h,&e.to_string(),false);
            SetFocus(EDIT);
            return;
        }
    }
    DestroyWindow(EDIT);
    if !EDIT_FONT.is_null() {
        DeleteObject(EDIT_FONT);
        EDIT_FONT = null_mut();
    }
    EDIT = null_mut();
    InvalidateRect(h,null(),0);
    if cancel || FIELD==166 {
        return;
    }
    let t = str16(&text);
    let mut s = state().lock().unwrap();
    let d = &mut s.d;
    if FIELD == 43 {
        d.block = t
    } else if let Ok(n) = t.parse::<u32>() {
        match FIELD {
            90 => {
                if n > 0 && d.opt.codec >= 5 {
                    drop(s);
                    msg(
                        h,
                        "Intel and AMD encoders use bitrate mode. Choose a CPU encoder for CRF.",
                        false,
                    );
                    return;
                }
                d.opt.crf = n.min(51)
            }
            91 => d.opt.limit = n.min(999999),
            92 => d.opt.gop = n.min(10000),
            93 => d.opt.hud = n.min(100),
            22 => {
                d.opt.crf = 0;
                d.opt.rate = n.clamp(100, 250000);
                d.opt.profile = 6
            }
            23 => d.opt.quality = n.clamp(50, 100),
            25 => d.opt.arate = n.clamp(32, 512),
            27 => d.opt.min = n.min(95),
            29 => d.opt.samples = n.clamp(1, 15),
            40 => d.cpu = n.clamp(5, 100),
            41 => d.gpu = n.clamp(5, 100),
            42 => d.idle = n.min(240),
            44 => {
                d.ram_mb = n.clamp(256, 262144);
                set_budget(d.ram_mb);
            }
            _ => (),
        }
    }
    save(&mut s);
    InvalidateRect(h, null(), 0);
}
fn showfile(p: &str) {
    let _ = Command::new("explorer.exe").arg(p).spawn();
}
fn folder_preset(o: &mut Opt, index: usize) {
    set_profile(o, index);
    o.adaptive = false;
}
#[test]
fn independent_folder_presets() {
    let mut d = Data::default();
    for profile in [4, 2] {
        let mut opt = Opt {
            adaptive: true,
            recycle: true,
            codec: 1,
            ..Default::default()
        };
        folder_preset(&mut opt, profile);
        d.rules.push(Rule {
            path: format!("folder{profile}"),
            opt,
            enabled: true,
        });
    }
    let mut saved: Data = serde_json::from_slice(&serde_json::to_vec(&d).unwrap()).unwrap();
    folder_preset(&mut saved.rules[0].opt, 0);
    let a = &saved.rules[0].opt;
    let b = &saved.rules[1].opt;
    assert_eq!(
        (a.profile, a.rate, a.adaptive, a.codec, a.recycle),
        (0, 7200, false, 1, true)
    );
    assert_eq!((b.profile, b.rate, b.quality), (2, 11000, 95));
    assert_eq!(d.rules[0].opt.profile, 4);
}
fn set_profile(o: &mut Opt, index: usize) {
    o.profile = index;
    if index != 6 {
        o.crf = 0;
    }
    if o.profile != 6 {
        (o.rate, o.quality) = [
            (7200, 93),
            (8500, 94),
            (11000, 95),
            (10000, 95),
            (4400, 88),
            (16000, 98),
            (7200, 93),
            (14500, 97),
            (10500, 96),
            (4800, 91),
            (5500, 95),
            (9200, 95),
        ][o.profile]
    }
}
fn update_batch(s: &mut State, o: &Opt) -> bool {
    apply_preset(&mut s.d.jobs, o);
    if let Some(i) = s.active {
        let j = &mut s.d.jobs[i];
        if !s.committing
            && j.status == "Running"
            && j.action == "Convert"
            && (j.opt.profile, j.opt.rate, j.opt.quality, j.opt.crf)
                != (o.profile, o.rate, o.quality, o.crf)
        {
            j.status = "Queued".into();
            apply_preset(std::slice::from_mut(j), o);
            j.status = "Running".into();
            s.restart = true;
            return true;
        }
    }
    false
}
#[test]
fn restart_gate() {
    let mut s = State::default();
    s.d.jobs.push(Job {
        status: "Running".into(),
        action: "Convert".into(),
        opt: Opt {
            recycle: true,
            ..Default::default()
        },
        ..Default::default()
    });
    s.active = Some(0);
    let mut o = Opt::default();
    set_profile(&mut o, 4);
    s.committing = true;
    assert!(!update_batch(&mut s, &o));
    s.committing = false;
    assert!(update_batch(&mut s, &o));
    assert!(s.restart && s.d.jobs[0].opt.recycle);
    assert_eq!(s.d.jobs[0].opt.rate, 4400);
    assert!(!update_batch(&mut s, &o));
}
const SPEEDS: [&str; 3] = ["Fast", "Balanced", "Quality"];
fn waiting(j: &Job) -> bool {
    j.status == "Queued" && j.action == "Convert"
}
fn source_rule(rules: &[Rule], file: &str) -> Option<usize> {
    let path = std::path::Path::new(file);
    for (level, parent) in path.ancestors().skip(1).enumerate() {
        if let Some(idx) = rules.iter().position(|r| {
            (level == 0 || r.opt.recursive)
                && std::path::Path::new(&r.path.to_lowercase())
                    == std::path::Path::new(&parent.to_string_lossy().to_lowercase())
        }) {
            return Some(idx);
        }
    }
    None
}
fn folder_counts(d: &Data) -> Vec<usize> {
    let mut counts = vec![0; d.rules.len()];
    for j in d.jobs.iter().filter(|j| waiting(j)) {
        if let Some(i) = source_rule(&d.rules, &j.path) {
            counts[i] += 1;
        }
    }
    counts
}
enum FolderChange {
    Codec(usize),
    Preset(usize),
    Speed(usize),
}
fn update_folder(d: &mut Data, idx: usize, change: FolderChange) {
    let Some(rule) = d.rules.get_mut(idx) else {
        return;
    };
    match change {
        FolderChange::Codec(codec) => rule.opt.codec = codec,
        FolderChange::Speed(speed) => rule.opt.speed = speed,
        FolderChange::Preset(profile) => folder_preset(&mut rule.opt, profile),
    }
    let opt = rule.opt.clone();
    for j in d.jobs.iter_mut().filter(|j| waiting(j)) {
        if source_rule(&d.rules, &j.path) != Some(idx) {
            continue;
        }
        match change {
            FolderChange::Codec(_) => j.opt.codec = opt.codec,
            FolderChange::Speed(_) => j.opt.speed = opt.speed,
            FolderChange::Preset(_) => {
                j.opt.profile = opt.profile;
                j.opt.quality = opt.quality;
                j.opt.rate = opt.rate;
                j.opt.crf = opt.crf;
                j.opt.adaptive = false;
            }
        }
    }
}
#[test]
fn folder_queue_scope() {
    let mut d = Data::default();
    for path in [r"C:\Clips\", r"C:\Clips\Separate"] {
        d.rules.push(Rule {
            path: path.into(),
            enabled: true,
            opt: Opt {
                speed: 1,
                recursive: false,
                ..Default::default()
            },
        });
    }
    for (file, status, action) in [
        ("clips/a.mp4", "Queued", "Convert"),
        ("Clips/b.mp4", "Queued", "Convert"),
        ("Clips/sub/c.mp4", "Queued", "Convert"),
        ("Clips/Separate/d.mp4", "Queued", "Convert"),
        ("ClipsExtra/e.mp4", "Queued", "Convert"),
        ("Clips/f.mp4", "Running", "Convert"),
        ("Clips/g.mp4", "Saved", "Convert"),
        ("Clips/h.mp4", "Queued", "Audio"),
    ] {
        d.jobs.push(Job {
            path: format!("C:/{file}"),
            status: status.into(),
            action: action.into(),
            watched: file.ends_with("b.mp4"),
            opt: Opt {
                profile: 1,
                speed: 2,
                codec: 1,
                recycle: true,
                ..Default::default()
            },
            ..Default::default()
        });
    }
    assert_eq!(folder_counts(&d), vec![2, 1]);
    update_folder(&mut d, 0, FolderChange::Speed(0));
    assert!(d.jobs[..2]
        .iter()
        .all(|j| j.opt.speed == 0 && j.opt.profile == 1));
    assert!(d.jobs[2..].iter().all(|j| j.opt.speed == 2));
    d.rules[0].opt.recursive = true;
    assert_eq!(folder_counts(&d), vec![3, 1]);
    update_folder(&mut d, 0, FolderChange::Codec(2));
    let mut d: Data = serde_json::from_slice(&serde_json::to_vec(&d).unwrap()).unwrap();
    assert_eq!(d.rules[0].opt.codec, 2);
    assert!(d.jobs[..3]
        .iter()
        .all(|j| j.opt.codec == 2 && j.opt.profile == 1 && j.opt.recycle));
    assert!(d.jobs[3..].iter().all(|j| j.opt.codec == 1));
    assert_eq!(d.jobs[0].opt.speed, 0);
    assert_eq!(d.jobs[2].opt.speed, 2);
    update_folder(&mut d, 0, FolderChange::Codec(1));
    update_folder(&mut d, 0, FolderChange::Preset(4));
    let d: Data = serde_json::from_slice(&serde_json::to_vec(&d).unwrap()).unwrap();
    assert!(d.jobs[..3].iter().all(|j| j.opt.profile == 4
        && j.opt.rate == 4400
        && j.opt.quality == 88
        && j.opt.recycle
        && j.opt.codec == 1));
    assert_eq!(d.jobs[2].opt.speed, 2);
    assert!(d.jobs[3..]
        .iter()
        .all(|j| j.opt.profile == 1 && j.opt.speed == 2));
    assert_eq!(d.rules[0].opt.speed, 0);
    assert_eq!(d.rules[1].opt.speed, 1);
}
fn set_waiting_speed(d: &mut Data, speed: usize) {
    for j in d.jobs.iter_mut().filter(|j| waiting(j)) {
        j.opt.speed = speed;
    }
}
fn set_speed(d: &mut Data, id: i32, speed: usize) {
    if id >= 4_000_000 {
        update_folder(d, (id - 4_000_000) as usize, FolderChange::Speed(speed));
    } else if id == 149 {
        set_waiting_speed(d, speed)
    } else if let Some(j) = d
        .jobs
        .get_mut((id - 3_000_000) as usize)
        .filter(|j| waiting(j))
    {
        j.opt.speed = speed
    }
}
fn waiting_speed(d: &Data) -> Option<usize> {
    let mut it = d.jobs.iter().filter(|j| waiting(j)).map(|j| j.opt.speed);
    let first = it.next()?;
    it.all(|i| i == first).then_some(first)
}
fn change_batch_speed(s: &mut State, expected: Option<usize>, speed: usize) -> bool {
    s.d.opt.speed = speed;
    set_waiting_speed(&mut s.d, speed);
    // The job may have advanced while the menu was open. Only restart the displayed clip.
    if s.active != expected || s.committing {
        return false;
    }
    let Some(i) = expected else {
        return false;
    };
    let j = &mut s.d.jobs[i];
    if j.status != "Running" || j.action != "Convert" || j.opt.speed == speed {
        return false;
    }
    j.opt.speed = speed;
    s.restart = true;
    s.stage = "Restarting with new speed…".into();
    true
}
#[test]
#[ignore = "runs isolated AV1 speed restart with FFmpeg"]
fn restart_speed_encode() {
    restart_encode(false)
}
#[test]
#[ignore = "runs isolated codec switch with FFmpeg"]
fn restart_codec_encode() {
    restart_encode(true)
}
#[cfg(test)]
fn restart_encode(switch: bool) {
    STATE.set(Default::default()).ok().unwrap();
    let dir = std::env::temp_dir().join(format!("BitWise-Speed-{}-{}", std::process::id(), now()));
    fs::create_dir(&dir).unwrap();
    {
        let file = |n: &str| Temp(dir.join(n).to_string_lossy().into_owned());
        let src = file("source.mp4");
        run(
            0,
            &[
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=640x360:rate=30:duration=4",
                "-c:v",
                "libx264",
                &src.0,
            ],
        )
        .unwrap();
        let old = Opt {
            codec: 1,
            speed: 2,
            ..Default::default()
        };
        {
            let mut s = state().lock().unwrap();
            s.d.jobs.push(Job {
                status: "Running".into(),
                action: "Convert".into(),
                opt: old.clone(),
                ..Default::default()
            });
            s.active = Some(0);
        }
        let signal = thread::spawn(move || {
            for _ in 0..500 {
                if PID.load(SeqCst) != 0 {
                    thread::sleep(Duration::from_millis(200));
                    let mut s = state().lock().unwrap();
                    assert!(if switch {
                        change_batch_codec(&mut s, Some(0), 2)
                    } else {
                        change_batch_speed(&mut s, Some(0), 0)
                    });
                    STOP.store(true, SeqCst);
                    return;
                }
                thread::sleep(Duration::from_millis(10));
            }
            panic!("encoder did not start")
        });
        let partial = file("partial.mp4");
        let interrupted = encode(&src.0, &partial.0, &old, 1, 1200, false, None);
        signal.join().unwrap();
        assert!(interrupted.is_err());
        STOP.store(false, SeqCst);
        let fast = {
            let mut s = state().lock().unwrap();
            assert!(s.restart);
            s.restart = false;
            s.d.jobs[0].opt.clone()
        };
        assert_eq!(fast.speed, if switch { 2 } else { 0 });
        let out = file("fast.mp4");
        encode(&src.0, &out.0, &fast, fast.codec, 1200, false, None).unwrap();
        let meta = probe(&out.0, true).unwrap();
        let v = video(&meta).unwrap();
        assert!(matches_output(v, if switch { 2 } else { 1 }, 10));
        assert_eq!(v["nb_read_frames"], "120");
    }
    fs::remove_dir(dir).unwrap();
}
#[test]
fn current_speed_scope() {
    let mut s = State::default();
    for status in ["Running", "Queued", "Queued"] {
        s.d.jobs.push(Job {
            action: "Convert".into(),
            status: status.into(),
            opt: Opt {
                speed: 1,
                recycle: true,
                ..Default::default()
            },
            ..Default::default()
        });
    }
    s.active = Some(0);
    s.d.jobs[1].opt.speed = 2;
    assert!(!change_batch_speed(&mut s, Some(0), 1));
    assert_eq!(waiting_speed(&s.d), Some(1));
    assert!(!change_batch_speed(&mut s, Some(1), 2));
    s.committing = true;
    assert!(!change_batch_speed(&mut s, Some(0), 2));
    assert!(!s.restart);
    s.committing = false;
    assert!(change_batch_speed(&mut s, Some(0), 0));
    assert!(s.restart && s.d.jobs[0].opt.recycle);
    assert_eq!(s.d.jobs[0].opt.speed, 0);
    assert_eq!(waiting_speed(&s.d), Some(0));
    assert_eq!(s.d.opt.speed, 0);
    s.active = None;
    s.d.jobs[0].status = "Saved".into();
    assert!(!change_batch_speed(&mut s, None, 2));
    assert_eq!(waiting_speed(&s.d), Some(2));
    assert_eq!(s.d.jobs[0].opt.speed, 0);
}
fn codec_family(codec: usize) -> usize {
    if codec == 0 {
        0
    } else if av1_mode(codec) {
        1
    } else {
        2
    }
}
fn change_batch_codec(s: &mut State, expected: Option<usize>, codec: usize) -> bool {
    // Keep a compatible hardware encoder when the selected format already matches.
    let set = |o: &mut Opt| {
        if codec_family(o.codec) != codec {
            o.codec = codec;
        }
    };
    set(&mut s.d.opt);
    for j in s.d.jobs.iter_mut().filter(|j| waiting(j)) {
        set(&mut j.opt);
    }
    let Some(i) = expected else { return false };
    if s.active != Some(i) || s.committing {
        return false;
    }
    let j = &mut s.d.jobs[i];
    if j.status != "Running" || j.action != "Convert" || codec_family(j.opt.codec) == codec {
        return false;
    }
    j.opt.codec = codec;
    s.restart = true;
    s.stage = "Restarting with new codec…".into();
    true
}
#[test]
fn batch_codec_scope() {
    let mut s = State::default();
    for (status, action, codec) in [
        ("Running", "Convert", 4),
        ("Queued", "Convert", 2),
        ("Queued", "Convert", 0),
        ("Saved", "Convert", 1),
        ("Queued", "Audio", 1),
    ] {
        s.d.jobs.push(Job {
            status: status.into(),
            action: action.into(),
            opt: Opt {
                codec,
                speed: 2,
                profile: 4,
                recycle: true,
                ..Default::default()
            },
            ..Default::default()
        });
    }
    s.active = Some(0);
    assert!(!change_batch_codec(&mut s, Some(0), 1));
    assert_eq!(s.d.jobs[0].opt.codec, 4);
    assert!(s.d.jobs[1..3].iter().all(|j| j.opt.codec == 1));
    s.committing = true;
    assert!(!change_batch_codec(&mut s, Some(0), 2));
    s.committing = false;
    assert!(!change_batch_codec(&mut s, Some(1), 2));
    assert!(change_batch_codec(&mut s, Some(0), 2));
    assert!(
        s.restart
            && s.d.jobs[..3].iter().all(|j| j.opt.codec == 2
                && j.opt.speed == 2
                && j.opt.profile == 4
                && j.opt.recycle)
    );
    assert!(s.d.jobs[3..].iter().all(|j| j.opt.codec == 1));
    assert_eq!(s.d.opt.codec, 2);
}
unsafe fn batch_codec_menu(h: HWND) {
    let (expected, current) = {
        let s = state().lock().unwrap();
        let codec = s.active.map_or(s.d.opt.codec, |i| s.d.jobs[i].opt.codec);
        (s.active, codec)
    };
    if let Some(codec) = pick_codec(
        h,
        current,
        "Queue + new jobs • codec change restarts active clip",
    ) {
        let mut s = state().lock().unwrap();
        if change_batch_codec(&mut s, expected, codec) {
            STOP.store(true, SeqCst);
        }
        save(&mut s);
    }
}
unsafe fn folder_codec_menu(h: HWND, idx: usize) {
    let (path, current) = {
        let s = state().lock().unwrap();
        let Some(r) = s.d.rules.get(idx) else { return };
        (r.path.clone(), r.opt.codec)
    };
    if let Some(codec) = pick_codec(h, current, "Folder codec • waiting and new clips") {
        let mut s = state().lock().unwrap();
        if s.d.rules.get(idx).is_some_and(|r| r.path == path) {
            update_folder(&mut s.d, idx, FolderChange::Codec(codec));
            save(&mut s);
        }
    }
}
unsafe fn pick_codec(h: HWND, current: usize, title: &str) -> Option<usize> {
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return None;
    }
    AppendMenuW(menu, MF_DISABLED | MF_GRAYED, 0, w(title).as_ptr());
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    for codec in [1, 2] {
        let checked = current != 0 && av1_mode(current) == av1_mode(codec);
        AppendMenuW(
            menu,
            MF_STRING | if checked { MF_CHECKED } else { 0 },
            codec,
            w(CODECS[codec]).as_ptr(),
        );
    }
    let mut p = POINT { x: 0, y: 0 };
    GetCursorPos(&mut p);
    let choice = popup::show(menu, TPM_RETURNCMD | TPM_NONOTIFY, p.x, p.y, 0, h, null());
    
    matches!(choice, 1 | 2).then_some(choice as usize)
}
unsafe fn speed_menu(h: HWND, id: i32) {
    let expected;
    let (title, current) = {
        let s = state().lock().unwrap();
        let d = &s.d;
        expected = s.active;
        if id == 150 {
            if let Some(i) = expected {
                if s.committing || d.jobs[i].action != "Convert" {
                    return;
                }
                (
                    "Queue + new jobs • speed change restarts active clip",
                    Some(d.jobs[i].opt.speed),
                )
            } else {
                ("Speed for queue + new manual jobs", Some(d.opt.speed))
            }
        } else if id >= 4_000_000 {
            let Some(r) = d.rules.get((id - 4_000_000) as usize) else {
                return;
            };
            ("Folder speed • waiting and new clips", Some(r.opt.speed))
        } else if id == 149 {
            ("Speed for all waiting conversions", waiting_speed(d))
        } else {
            let Some(j) = d.jobs.get((id - 3_000_000) as usize).filter(|j| waiting(j)) else {
                return;
            };
            ("Speed for this clip", Some(j.opt.speed))
        }
    };
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return;
    }
    AppendMenuW(menu, MF_DISABLED | MF_GRAYED, 0, w(title).as_ptr());
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    for (i, label) in SPEEDS.iter().enumerate() {
        AppendMenuW(
            menu,
            MF_STRING | if current == Some(i) { MF_CHECKED } else { 0 },
            i + 1,
            w(label).as_ptr(),
        );
    }
    let mut p = POINT { x: 0, y: 0 };
    GetCursorPos(&mut p);
    let choice = popup::show(menu, TPM_RETURNCMD | TPM_NONOTIFY, p.x, p.y, 0, h, null());
    
    if (1..=3).contains(&choice) {
        let mut s = state().lock().unwrap();
        if id == 150 {
            if change_batch_speed(&mut s, expected, choice as usize - 1) {
                STOP.store(true, SeqCst);
            }
        } else {
            set_speed(&mut s.d, id, choice as usize - 1);
        }
        save(&mut s);
    }
}
#[test]
fn speed_scope() {
    let mut d = Data::default();
    for (status, action) in [
        ("Queued", "Convert"),
        ("Queued", "Convert"),
        ("Running", "Convert"),
        ("Queued", "Audio"),
        ("Completed", "Convert"),
    ] {
        d.jobs.push(Job {
            status: status.into(),
            action: action.into(),
            opt: Opt {
                speed: 1,
                profile: 4,
                ..Default::default()
            },
            ..Default::default()
        })
    }
    d.rules.push(Rule {
        path: "Videos".into(),
        enabled: true,
        opt: Opt::default(),
    });
    set_speed(&mut d, 3_000_000, 2);
    assert_eq!(waiting_speed(&d), None);
    assert_eq!(d.jobs[1].opt.speed, 1);
    set_speed(&mut d, 149, 0);
    set_speed(&mut d, 4_000_000, 2);
    let d: Data = serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
    assert_eq!(waiting_speed(&d), Some(0));
    assert_eq!(d.rules[0].opt.speed, 2);
    assert_eq!(d.opt.speed, 1);
    assert!(d.jobs[2..].iter().all(|j| j.opt.speed == 1));
    assert!(d.jobs.iter().all(|j| j.opt.profile == 4));
}
fn edit_waiting_clip(d: &mut Data, idx: usize, key: &str, change: FolderChange) -> bool {
    let Some(j) = d.jobs.get_mut(idx).filter(|j| waiting(j) && j.key == key) else {
        return false;
    };
    match change {
        FolderChange::Preset(index) => folder_preset(&mut j.opt, index),
        FolderChange::Codec(codec) => {
            if codec_family(j.opt.codec) != codec {
                j.opt.codec = codec;
            }
        }
        FolderChange::Speed(speed) => j.opt.speed = speed,
    }
    true
}
#[test]
fn individual_queue_settings() {
    let mut d = Data::default();
    for key in ["a", "b"] {
        d.jobs.push(Job {
            key: key.into(),
            status: "Queued".into(),
            action: "Convert".into(),
            opt: Opt {
                codec: 1,
                speed: 2,
                profile: 1,
                recycle: true,
                ..Default::default()
            },
            ..Default::default()
        });
    }
    assert!(edit_waiting_clip(&mut d, 1, "b", FolderChange::Preset(4)));
    assert!(edit_waiting_clip(&mut d, 1, "b", FolderChange::Codec(2)));
    let mut d: Data = serde_json::from_slice(&serde_json::to_vec(&d).unwrap()).unwrap();
    let a = &d.jobs[0].opt;
    assert_eq!((a.profile, a.codec, a.speed), (1, 1, 2));
    let b = &d.jobs[1].opt;
    assert_eq!(
        (b.profile, b.codec, b.speed, b.quality, b.rate, b.recycle),
        (4, 2, 2, 88, 4400, true)
    );
    assert!(!edit_waiting_clip(&mut d, 0, "b", FolderChange::Codec(2)));
    d.jobs[1].status = "Running".into();
    assert!(!edit_waiting_clip(&mut d, 1, "b", FolderChange::Preset(2)));
}
unsafe fn clip_menu(h: HWND, idx: usize, preset: bool) {
    let (key, profile, codec) = {
        let s = state().lock().unwrap();
        let Some(j) = s.d.jobs.get(idx).filter(|j| waiting(j)) else {
            return;
        };
        (j.key.clone(), j.opt.profile, j.opt.codec)
    };
    let choice = if preset {
        profile_popup(h, false, profile, None, true).map(FolderChange::Preset)
    } else {
        pick_codec(h, codec, "Codec for this clip").map(FolderChange::Codec)
    };
    if let Some(change) = choice {
        let mut s = state().lock().unwrap();
        if edit_waiting_clip(&mut s.d, idx, &key, change) {
            save(&mut s);
        }
    }
}
unsafe fn choose_profile(
    h: HWND,
    footer: bool,
    current: usize,
    folder: Option<&str>,
) -> Option<usize> {
    profile_popup(h, footer, current, folder, false)
}
unsafe fn profile_popup(
    h: HWND,
    footer: bool,
    current: usize,
    folder: Option<&str>,
    clip: bool,
) -> Option<usize> {
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return None;
    }
    AppendMenuW(
        menu,
        MF_DISABLED | MF_GRAYED,
        0,
        w(&if clip {
            "Preset for this clip".into()
        } else {
            folder
                .map(|p| format!("Folder preset • {}", name(p).replace("&", "&&")))
                .unwrap_or_else(|| "Queue + new jobs • restarts active encode".into())
        })
        .as_ptr(),
    );
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    for (i, name) in PROFILES.iter().enumerate() {
        AppendMenuW(
            menu,
            MF_STRING | if current == i { MF_CHECKED } else { 0 },
            i + 1,
            w(name).as_ptr(),
        );
    }
    let v = View::window(h);
    let (x, y) = if footer {
        (
            566 + v.extra + 205
                - v.left
                - v.side
                - if PAGE == 1 {
                    if v.extra + 205 - v.left - v.side >= 185 {
                        351
                    } else {
                        163
                    }
                } else {
                    0
                },
            618 + v.tall - v.top,
        )
    } else {
        (238, 185)
    };
    let mut p = POINT {
        x: v.x + x * v.w / 1060,
        y: v.y + y * v.h / 690,
    };
    if clip {
        GetCursorPos(&mut p);
    } else {
        ClientToScreen(h, &mut p);
    }
    let id = popup::show(
        menu,
        TPM_RETURNCMD | TPM_NONOTIFY | if footer { TPM_BOTTOMALIGN } else { 0 },
        p.x,
        p.y,
        0,
        h,
        null(),
    );
    
    (1..=PROFILES.len() as i32)
        .contains(&id)
        .then(|| id as usize - 1)
}
fn needs_preset(j: &Job, o: &Opt) -> bool {
    j.status == "Queued"
        && j.action == "Convert"
        && (j.opt.profile, j.opt.rate, j.opt.quality, j.opt.crf)
            != (o.profile, o.rate, o.quality, o.crf)
}
fn apply_preset(jobs: &mut [Job], o: &Opt) {
    for j in jobs.iter_mut().filter(|j| needs_preset(j, o)) {
        j.opt.profile = o.profile;
        j.opt.rate = o.rate;
        j.opt.quality = o.quality;
        j.opt.crf = o.crf;
    }
}
#[test]
fn preset_changes_waiting_conversions_only() {
    let mut jobs: Vec<_> = [
        ("Queued", "Convert"),
        ("Running", "Convert"),
        ("Replaced", "Convert"),
        ("Queued", "Audio"),
        ("Queued", "Analyze"),
    ]
    .into_iter()
    .map(|(status, action)| Job {
        status: status.into(),
        action: action.into(),
        opt: Opt {
            codec: 1,
            recycle: true,
            retain: 7,
            crf: 19,
            ..Default::default()
        },
        ..Default::default()
    })
    .collect();
    let o = Opt {
        profile: 4,
        rate: 4400,
        quality: 88,
        ..Default::default()
    };
    apply_preset(&mut jobs, &o);
    assert!(!needs_preset(&jobs[0], &o));
    let a = &jobs[0].opt;
    assert_eq!(
        (a.profile, a.rate, a.quality, a.crf, a.codec, a.recycle, a.retain),
        (4, 4400, 88, 0, 1, true, 7)
    );
    assert!(jobs[1..]
        .iter()
        .all(|j| j.opt.profile == 0 && j.opt.crf == 19));
}
unsafe fn click(h: HWND, id: i32) -> R<()> {
    let o = state().lock().unwrap().d.opt.clone();
    match id {
        90..=93 => {
            let v = [o.crf, o.limit, o.gop, o.hud][(id - 90) as usize];
            edit(h, id, &v.to_string())
        }
        95 | 96 => {
            let mut s = state().lock().unwrap();
            let o = &mut s.d.opt;
            if id == 95 {
                o.height = match o.height {
                    0 => 1440,
                    1440 => 1080,
                    1080 => 720,
                    720 => 480,
                    _ => 0,
                }
            } else {
                o.fps = match o.fps {
                    0 => 120,
                    120 => 60,
                    60 => 30,
                    30 => 24,
                    _ => 0,
                }
            }
            save(&mut s)
        }
        94 => {
            let mut s = state().lock().unwrap();
            s.d.opt.hdr = !s.d.opt.hdr;
            save(&mut s)
        }
        110 | 111 => {
            live::LIST = id == 111;
            live::TOP = 0;
            let mut s = state().lock().unwrap();
            s.d.list_view = live::LIST;
            save(&mut s);
        }
        116 | 117 | 20 => {
            let selected = if id == 116 {
                None
            } else {
                let Some(index) = choose_profile(h, id == 117, o.profile, None) else {
                    return Ok(());
                };
                Some(index)
            };
            let mut s = state().lock().unwrap();
            if let Some(index) = selected {
                set_profile(&mut s.d.opt, index);
            }
            let new = s.d.opt.clone();
            if update_batch(&mut s, &new) {
                STOP.store(true, SeqCst);
                s.stage = "Restarting with new preset…".into();
            }
            save(&mut s);
            if !s.error.is_empty() {
                return Err(s.error.clone().into());
            }
        }
        112 => live::TOP = 0,
        113 | 115 => {
            library::close();
            montage::OPEN.store(false,SeqCst);
            live::SETTINGS = id == 115;
            PAGE = 1;
            SetTimer(h, 1, 500, None);
        }
        121..=127 => update::click(id)?,
        146..=148 => update::respond(id)?,
        140 => {
            cancel_hover(h);
            if PEEK.load(SeqCst) {
                dismiss_menu(h);
            } else if View::window(h).side == 58 {
                animate_menu(h, true);
                library::resize(h);
                position_editor(h);
            }
        }
        143 => click(h, 9)?,
        144 => showfile("https://github.com/PlasticBuild"),
        145 => {
            let running = state().lock().unwrap().active.is_some();
            click(h, if running { 1 } else { 2 })?;
        }
        180..=194=>montage::action(h,id)?,
        11_000_000.. => recovery::restore((id-11_000_000) as usize)?,
        10_000_000.. => {
            click(h,118)?;
            review::MODE.store(1,SeqCst);
            review::select(Some((id-10_000_000) as usize));
        }
        130..=132 => {
            library::control(id, 0);
            if id == 130 {
                if montage::OPEN.load(SeqCst){PAGE=0;}
                SetTimer(h, 1, 500, None);
            }
        }
        165 => {
            let mut s=state().lock().unwrap();
            s.d.review_busy_cpu=!s.d.review_busy_cpu;
            save(&mut s);
        }
        166 => edit(h,166,&review::prompt_text().replace('\n',"\r\n")),
        167 => review::save_prompt(review::DEFAULT_PROMPT)?,
        169 => apply(h,false),
        176 => apply(h,true),
        163 => review::move_to_bin(h)?,
        141 | 154..=157 => {
            live::TOP=0;
            library::select(None);
            review::MODE.store(if id==141 {0}else{(id-153) as u32},SeqCst);
        }
        195..=200 => library::trim_control(h,id)?,
        209 => {
            if let Some(path)=pick_named(h,false,Some("Choose a video to trim"))?.into_iter().next(){
                playback::play(h,&path)?;
                library::begin_trim();
            }
        }
        205 => review::choose_model(h)?,
        206 => review::toggle_trim(h)?,
        207 => {click(h,0)?;montage::action(h,180)?;}
        210 => click(h,168)?,
        211 => {click(h,118)?;click(h,154)?;}
        212..=214 => review::filter_events(id-212),
        215 => review::reanalyze(h)?,
        216..=218 => trim::RATE.store((id-216) as u32,SeqCst),
        219 => {
            if let Some(path)=pick_named(h,false,Some("Choose a video to speed up quiet parts"))?.into_iter().next(){
                trim::speed_up(h,path)?;
            }
        }
        158 => review::settings(h,None)?,
        159 => review::settings(h,library::folder_path())?,
        9_000_000.. => {
            let path=state().lock().unwrap().d.rules.get((id-9_000_000) as usize).ok_or("Folder unavailable")?.path.clone();
            review::settings(h,Some(path))?;
        }
        8_000_000..=8_999_999 => review::select(Some((id-8_000_000) as usize)),
        160 => review::select(None),
        161 | 162 => review::page(id==162),
        170..=175 => review::play_event(h,(id-170) as usize)?,
        142 => library::recompress(h)?,
        153 => library::export_current(h)?,
        152 => {
            let paths = pick(h, false)?;
            match paths.as_slice() {
                [] => {}
                [p] => playback::play(h, p)?,
                _ => return Err("Select one video for playback.".into()),
            }
        }
        151 => batch_codec_menu(h),
        7_000_000.. => clip_menu(h, (id - 7_000_000) as usize, false),
        6_000_000..=6_999_999 => clip_menu(h, (id - 6_000_000) as usize, true),
        5_000_000..=5_999_999 => folder_codec_menu(h, (id - 5_000_000) as usize),
        149 | 150 | 3_000_000..=4_999_999 => speed_menu(h, id),
        2_000_000..=2_999_999 => library::select(Some((id - 2_000_000) as usize)),
        1_000_000.. => {
            let path = {
                let s = state().lock().unwrap();
                let j =
                    s.d.jobs
                        .get((id - 1_000_000) as usize)
                        .filter(|j| library::included(j))
                        .ok_or("Video unavailable")?;
                j.output.clone()
            };
            playback::play(h, &path)?;
        }
        0..=9 | 118 | 168 | 208 => {
            library::close();
            review::select(None);
            montage::OPEN.store(false,SeqCst);
            let id = if id == 118 { 10 } else if id==168 {11} else if id==208 {12} else { id };
            if id == 1 {
                live::SETTINGS = false
            }
            if id == 10 {
                review::MODE.store(0,SeqCst);
                library::select(None);
            }
            if id == 2 || id == 10 {
                live::TOP = 0
            }
            if PAGE == 7 && id != 7 {
                studio::unload()
            }
            PAGE = id;
            SetTimer(
                h,
                1,
                if id == 7 {
                    83
                } else if id == 1 || id == 2 || id == 10 {
                    500
                } else {
                    1500
                },
                None,
            );
            OFFSET = 0
        }
        71..=88 => studio::click_tool(h, id)?,
        5000..=9999 => {
            let idx = (id - 5000) as usize;
            let rule = state().lock().unwrap().d.rules[idx].clone();
            if let Some(profile) = choose_profile(h, false, rule.opt.profile, Some(&rule.path)) {
                let mut s = state().lock().unwrap();
                update_folder(&mut s.d, idx, FolderChange::Preset(profile));
                save(&mut s);
            }
        }
        10..=14 => {
            let mut o = o;
            let folder = id == 11 || id == 14;
            let mut paths = pick(h, folder)?;
            if paths.is_empty() {
                return Ok(());
            }
            if folder {
                let Some(profile) = choose_profile(h, false, o.profile, Some(&paths[0])) else {
                    return Ok(());
                };
                folder_preset(&mut o, profile);
            }
            if o.recycle&&matches!(id,10|11|14)&&!msg(h,&format!("Replace originals with verified lossy MP4s? {} Applies to future files in a new rule. Keep an independent backup.",if o.retain==0{"Originals go to the Recycle Bin.".into()}else{format!("Originals are held for {} days then recycled.",o.retain)}),true){return Ok(())}
            if folder {
                let p = paths.remove(0);
                files(&p, o.recursive, &mut paths);
                if id == 14 {
                    let mut s = state().lock().unwrap();
                    if s.d.rules.iter().any(|r| r.path.eq_ignore_ascii_case(&p)) {
                        return Err("Folder already registered".into());
                    }
                    for file in paths {
                        if let Ok(k) = key(&file) {
                            s.d.seen.push(k)
                        }
                    }
                    s.d.rules.push(Rule {
                        path: p,
                        opt: o,
                        enabled: true,
                    });
                    save(&mut s);
                    return Ok(());
                }
            }
            queue(
                paths,
                o,
                match id {
                    12 => "Analyze",
                    13 => "Audio",
                    _ => "Convert",
                },
                None,
            );
            PAGE = 2;
            live::TOP = 0;
            SetTimer(h, 1, 500, None);
            OFFSET = 0
        }
        15 => {
            let p = home().join(format!("results-{}.json", now()));
            fs::write(
                &p,
                serde_json::to_vec_pretty(&state().lock().unwrap().d.jobs)?,
            )?;
            showfile(&home().to_string_lossy())
        }
        16 => showfile("shell:RecycleBinFolder"),
        17 => {
            let paths = pick(h, true)?;
            if let Some(path) = paths.first() {
                let p = path.clone();
                thread::spawn(move || {
                    let mut list = vec![];
                    files(&p, true, &mut list);
                    let mut sizes: HashMap<u64, Vec<String>> = HashMap::new();
                    for f in list {
                        if let Ok(m) = fs::metadata(&f) {
                            sizes.entry(m.len()).or_default().push(f)
                        }
                    }
                    let mut result = String::from("Exact video duplicates\n");
                    for group in sizes.values().filter(|x| x.len() > 1) {
                        let mut hashes = HashMap::new();
                        for f in group {
                            if wait().is_err() {
                                return;
                            }
                            if let Ok(k) = hash(f) {
                                if let Some(old) = hashes.insert(k, f) {
                                    result += &format!("\n{old}\n{f}\n")
                                }
                            }
                        }
                    }
                    let path = home().join("duplicates.txt");
                    if fs::write(&path, result).is_ok() {
                        let _ = Command::new("notepad.exe").arg(path).spawn();
                    }
                });
            }
        }
        18 => {
            let mut s = state().lock().unwrap();
            for j in &mut s.d.jobs {
                if j.status == "Queued" {
                    j.status = "Cancelled".into()
                }
            }
            save(&mut s)
        }
        46 | 47 => {
            let mut s = state().lock().unwrap();
            s.d.ram_mb = (id - 46) as u32;
            set_budget(s.d.ram_mb);
            save(&mut s);
        }
        44 => {
            let current = state().lock().unwrap().d.ram_mb;
            edit(h, 44, &if current > 1 { current } else { 2048 }.to_string());
        }
        48 => click(h, 5)?,
        21..=31 | 40..=43 => {
            let mut s = state().lock().unwrap();
            let d = &mut s.d;
            let o = &mut d.opt;
            let mut n = None;
            match id {
                21 => o.codec = next_encoder(o.codec, o.depth, d.encoders, o.crf),
                22 => n = Some(o.rate),
                23 => n = Some(o.quality),
                24 => o.audio = (o.audio + 1) % 3,
                25 => n = Some(o.arate),
                26 => o.speed = (o.speed + 1) % 3,
                27 => n = Some(o.min),
                28 => {
                    o.depth = 18 - o.depth;
                    if o.codec >= 3 && d.encoders & hardware_bit(o.codec, o.depth) == 0 {
                        o.codec = if av1_mode(o.codec) { 1 } else { 2 }
                    }
                }
                29 => n = Some(o.samples),
                30 => o.recursive = !o.recursive,
                31 => o.recycle = !o.recycle,
                40 => n = Some(d.cpu),
                41 => n = Some(d.gpu),
                42 => n = Some(d.idle),
                _ => (),
            }
            let value = if id == 43 {
                Some(d.block.clone())
            } else {
                n.map(|v| v.to_string())
            };
            save(&mut s);
            drop(s);
            if let Some(v) = value {
                edit(h, id, &v)
            }
        }
        45 => showfile(&home().to_string_lossy()),
        50 => {
            PAUSE.fetch_xor(true, SeqCst);
            tray(h, NIM_MODIFY);
        }
        51 => {
            let mut s = state().lock().unwrap();
            if s.active.is_some() || studio::TASK.load(SeqCst) {
                s.restart = false;
                STOP.store(true, SeqCst)
            }
        }
        60 => OFFSET = OFFSET.saturating_sub(6),
        61 => OFFSET += 6,
        10000..=29999 => {
            let mut s = state().lock().unwrap();
            let i = (id % 10000) as usize;
            if id >= 20000 {
                s.d.rules.remove(i);
            } else {
                let r = &mut s.d.rules[i];
                r.enabled = !r.enabled;
            }
            save(&mut s)
        }
        30000.. => {
            let i = (id - 30000) as usize;
            let j = state().lock().unwrap().d.jobs[i].clone();
            let q = j.status == "Queued";
            let mut t = format!(
                "{}\n{}\n{}\n\n{}\n{}\n\n{}",
                j.path,
                j.status,
                profile(&j.opt),
                j.note,
                j.output,
                if q {
                    "Cancel this waiting job?"
                } else {
                    "Open containing folder?"
                }
            );
            if j.status == "Analyzed" {
                t += "\nTrial sizes are video-only. Totals include estimated audio."
            }
            if j.status == "Saved"
                && j.action == "Convert"
                && Path::new(&j.path).exists()
                && Path::new(&j.output).exists()
                && !blocked()
            {
                if msg(h, "Open the synchronized visual comparison?", true) {
                    PAGE = 7;
                    SetTimer(h, 1, 83, None);
                    studio::compare(vec![j.path.clone(), j.output.clone()]);
                    return Ok(());
                }
            }
            if msg(h, &t, true) {
                if q {
                    let mut s = state().lock().unwrap();
                    if s.d.jobs[i].status == "Queued" {
                        s.d.jobs[i].status = "Cancelled".into();
                        save(&mut s)
                    }
                } else if let Some(p) = Path::new(&j.path).parent() {
                    showfile(&p.to_string_lossy())
                }
            }
        }
        _ => (),
    }
    Ok(())
}
std::arch::global_asm!(include_str!(concat!(env!("OUT_DIR"), "/icon.s")));
unsafe fn embedded_icon(size: i32) -> HICON {
    LoadImageW(GetModuleHandleW(null()), 1usize as *const u16, IMAGE_ICON, size, size, LR_SHARED)
}
unsafe fn brand() -> HICON {
    static ICON: OnceLock<usize> = OnceLock::new();
    *ICON.get_or_init(|| {
        let embedded = embedded_icon(GetSystemMetrics(SM_CXICON));
        if !embedded.is_null() { return embedded as usize; }
        let file = std::env::current_exe()
            .unwrap()
            .with_file_name("BitWise.ico");
        let h = LoadImageW(
            null_mut(),
            w(&file.to_string_lossy()).as_ptr(),
            IMAGE_ICON,
            32,
            32,
            LR_LOADFROMFILE,
        );
        if h.is_null() {
            LoadIconW(null_mut(), IDI_APPLICATION) as usize
        } else {
            h as usize
        }
    }) as HICON
}
const TRAY_TIMER: usize = 8;
fn tip_part(s: &str, max: usize) -> String {
    if s.encode_utf16().count() <= max {
        return s
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
    }
    let mut out = String::new();
    let mut used = 0;
    for ch in s.chars() {
        if used + ch.len_utf16() > max - 1 {
            return out + "…";
        }
        used += ch.len_utf16();
        out.push(if ch.is_control() { ' ' } else { ch });
    }
    out
}
fn tray_text(s: &State, m: &live::Meter, paused: bool) -> String {
    let waiting = s.d.jobs.iter().filter(|j| j.status == "Queued").count();
    let active = s.active.and_then(|i| s.d.jobs.get(i));
    let mut status = if paused {
        "Paused".to_string()
    } else if s.reviewing.is_some() && !review_held(s) {
        tip_part(&s.stage,39)
    } else if !s.hold.is_empty() {
        format!("Waiting · {}", tip_part(&s.hold, 23))
    } else if active.is_none() {
        if waiting == 0 {
            "Idle".into()
        } else {
            "Ready".into()
        }
    } else if s.stage.is_empty() {
        "Starting".into()
    } else {
        tip_part(&s.stage, 39)
    };
    if active.is_some()
        && m.duration > 0.
        && (m.frame > 0 || m.time > 0. || s.stage.starts_with("Encoding"))
    {
        status = format!("{}% · {}", live::percent(m), status);
    }
    let mut text = format!(
        "BitWise Video · {waiting} in queue\n{}",
        tip_part(&status, 39)
    );
    if active.is_some() || waiting > 0 {
        text.push('\n');
        text.push_str(&tip_part(
            &live::eta(s, m, paused || !s.hold.is_empty()),
            40,
        ));
    }

    if let Some(j) = active {
        text.push('\n');
        text.push_str(&tip_part(
            &name(&j.path),
            127usize.saturating_sub(text.encode_utf16().count()).max(1),
        ));
    }
    text
}
#[test]
fn tray_status() {
    let mut s = State::default();
    let mut m = live::Meter::default();
    assert_eq!(tray_text(&s, &m, false), "BitWise Video · 0 in queue\nIdle");
    let mut j = Job::default();
    j.status = "Running".into();
    j.path = "🎞".repeat(100);
    s.d.jobs.push(j.clone());
    s.active = Some(0);
    j.status = "Queued".into();
    s.d.jobs.push(j.clone());
    j.status = "Replaced".into();
    s.d.jobs.push(j);
    s.stage = "Encoding AV1".into();
    m.duration = 40.;
    m.time = 11.;
    let text = tray_text(&s, &m, false);
    assert!(text.contains("1 in queue\n27% · Encoding AV1"));
    assert!(text.ends_with('…') && text.encode_utf16().count() <= 127);
    assert!(text.contains("Clip ~") && text.contains("Queue ~"));
    assert!(tray_text(&s, &m, true).contains("27% · Paused"));
    s.hold = "Fullscreen application".into();
    assert!(tray_text(&s, &m, false).contains("Waiting · Fullscreen application"));
}
thread_local! {static LAST_TIP:std::cell::RefCell<String>=Default::default();}
unsafe fn tray(h: HWND, op: u32) {
    let mut n: NOTIFYICONDATAW = zeroed();
    n.cbSize = std::mem::size_of_val(&n) as _;
    n.hWnd = h;
    n.uID = 1;
    if op == NIM_DELETE {
        Shell_NotifyIconW(op, &n);
        return;
    }
    let tip = {
        let s = state().lock().unwrap();
        let m = live::meter().lock().unwrap();
        tray_text(&s, &m, PAUSE.load(SeqCst))
    };
    if op == NIM_MODIFY && LAST_TIP.with(|last| *last.borrow() == tip) {
        return;
    }
    n.uFlags = NIF_TIP;
    if op == NIM_ADD {
        n.uFlags |= NIF_ICON | NIF_MESSAGE;
        n.uCallbackMessage = WM_APP + 8;
        n.hIcon = brand();
    }
    let t = w(&tip);
    n.szTip[..t.len()].copy_from_slice(&t);
    if Shell_NotifyIconW(op, &n) != 0 {
        LAST_TIP.with(|last| *last.borrow_mut() = tip);
    } else if op == NIM_MODIFY {
        tray(h, NIM_ADD);
    }
}
unsafe fn style_caption(h: HWND) {
    // Immersive dark controls, then Windows 11 caption and text in COLORREF order.
    for (attr, value) in [(20, 1), (35, 0x402e15), (36, 0xffffff)] {
        windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute(
            h,
            attr,
            (&value as *const i32).cast(),
            4,
        );
    }
}

unsafe extern "system" fn wnd(h: HWND, m: u32, a: usize, b: isize) -> isize {
    match m {
        WM_CTLCOLOREDIT if FIELD==166 && !EDIT.is_null() && b as HWND==EDIT => {
            let dc=a as HDC;
            SetTextColor(dc,rgb(FG));
            SetBkColor(dc,rgb(0x101d2d));
            SetDCBrushColor(dc,rgb(0x101d2d));
            return GetStockObject(DC_BRUSH) as isize
        }
        seek::READY=>{seek::ready(a);return 0;}
        WM_TIMER if a==seek::TIMER=>{seek::track(h);return 0;}
        WM_KILLFOCUS | WM_MOVE=>{seek::hide();return DefWindowProcW(h,m,a,b);}
        WM_MEASUREITEM | WM_DRAWITEM if a == 0 && b != 0 && popup::paint(h,m,b) => return 1,
        export::FINISHED => {
            export::finished(h);
            return 0;
        }
        WM_DROPFILES => {
            playback::dropped(h, a as HDROP);
            return 0;
        }
        WM_COPYDATA => return playback::receive(h, b),
        playback::SHOW_FILE => {
            playback::pending(h);
            return 0;
        }
        WM_SETTINGCHANGE => {
            UI_FACE.with(|f| *f.borrow_mut() = None);
            position_editor(h);
            InvalidateRect(h, null(), 0);
        }
        WM_GETMINMAXINFO => {
            let info = &mut *(b as *mut MINMAXINFO);
            let dpi = GetDpiForWindow(h).max(96) as i32;
            info.ptMinTrackSize = POINT {
                x: 840 * dpi / 96,
                y: 575 * dpi / 96,
            };
        }
        WM_DPICHANGED => {
            let r = &*(b as *const RECT);
            SetWindowPos(
                h,
                null_mut(),
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        WM_PAINT => paint(h),
        WM_ERASEBKGND => return 1,
        WM_XBUTTONUP if a>>16==XBUTTON1 as usize=>{navigate_back(h);return 1;}
        WM_APPCOMMAND if ((b>>16)&0xfff)==1=>{navigate_back(h);return 1;}
        WM_TIMER if a==library::CLICK_TIMER=>{library::single(h);InvalidateRect(h,null(),0);}
        WM_TIMER if a == TRAY_TIMER => {
            live::tick_work(!blocked());
            tray(h, NIM_MODIFY);
        }
        WM_TIMER if a == live::HOVER_TIMER => {
            InvalidateRect(h, null(), 0);
        }
        WM_TIMER if a == PAGE_TIMER => {
            if TRANSITION.with(|t| {
                t.borrow()
                    .as_ref()
                    .is_none_or(|f| f.start.elapsed() >= PAGE_DURATION)
            }) {
                stop_transition(h);
            }
            InvalidateRect(h, null(), 0);
        }
        WM_TIMER if a == LEAVE_TIMER => {
            if LEAVE.with(|t| t.borrow().due(Instant::now())) {
                let mut pt: POINT = zeroed();
                GetCursorPos(&mut pt);
                let here = WindowFromPoint(pt) == h;
                ScreenToClient(h, &mut pt);
                let v = View::window(h);
                let (x, y) = v.local(pt.x, pt.y);
                if here
                    && x >= v.left
                    && x < v.left + 205
                    && y >= v.top
                    && y < v.top + v.full_height
                {
                    cancel_leave(h);
                } else {
                    dismiss_menu(h);
                }
            }
        }
        WM_TIMER if a == SLIDE_TIMER => {
            if SLIDE.with(|s| {
                s.get()
                    .is_none_or(|a| a.start.elapsed() >= Duration::from_millis(200))
            }) {
                stop_slide(h);
            }
            InvalidateRect(h, null(), 0);
        }
        WM_TIMER if a == MENU_TIMER => {
            if MENU_ARMED.load(SeqCst) {
                cancel_hover(h);
                let mut pt: POINT = zeroed();
                GetCursorPos(&mut pt);
                let here = WindowFromPoint(pt) == h;
                ScreenToClient(h, &mut pt);
                let v = View::window(h);
                let (x, y) = v.local(pt.x, pt.y);
                if here
                    && v.side == 58
                    && x >= v.left
                    && x < v.left + 58
                    && y >= v.top
                    && y < v.top + v.full_height
                    && !PEEK.load(SeqCst)
                    && EDIT.is_null()
                    && !live::DRAG
                {
                    let _ = click(h, 140);
                    InvalidateRect(h, null(), 0);
                }
            }
        }
        WM_TIMER => {
            if a == 1 {
                update::swap();
            }
            if IsWindowVisible(h) != 0 {
                InvalidateRect(h, null(), 0);
            }
            if EXIT.load(SeqCst)
                && !studio::TASK.load(SeqCst)
                && state().lock().unwrap().active.is_none()
            {
                DestroyWindow(h);
            }
        }
        WM_MOUSEWHEEL if PAGE==10 && review::showing()=>{}
        WM_MOUSEWHEEL if PAGE == 2 || (PAGE == 10 && !library::PLAYING.load(SeqCst)) => {
            let delta = ((a >> 16) as i16) as i32;
            live::TOP = (live::TOP - delta * (if live::LIST { 110 } else { 146 }) / 120)
                .clamp(0, live::MAX);
            InvalidateRect(h, null(), 0);
        }
        WM_KEYDOWN if update::visible() => {
            if a == 27 {
                if let Err(e) = update::respond(147) {
                    msg(h, &e.to_string(), false);
                }
                InvalidateRect(h, null(), 0);
            }
        }
        WM_MOUSEWHEEL if update::visible() => {}
        WM_KEYDOWN if a == 0x78 || (a == 27 && PEEK.load(SeqCst)) => {
            if b & (1 << 30) == 0 {
                if PEEK.load(SeqCst) {
                    dismiss_menu(h)
                } else if a == 0x78 && View::window(h).side == 58 {
                    let _ = click(h, 140);
                    InvalidateRect(h, null(), 0);
                }
            }
        }
        WM_KEYDOWN if library::PLAYING.load(SeqCst) && matches!(a, 27 | 32 | 77) => {
            if b & (1 << 30) == 0 {
                let _ = click(
                    h,
                    match a {
                        27 => 130,
                        32 => 131,
                        _ => 132,
                    },
                );
                InvalidateRect(h, null(), 0);
            }
            return 0;
        }
        WM_KEYDOWN if PAGE==0 && montage::OPEN.load(SeqCst) && a==27 => {navigate_back(h);}
        WM_KEYDOWN if PAGE==10 && review::showing() => {
            if a==27{review::select(None);InvalidateRect(h,null(),0);}
        }
        WM_KEYDOWN if PAGE == 2 || (PAGE == 10 && !library::PLAYING.load(SeqCst)) => {
            let inc = match a {
                36 => -live::MAX,
                35 => live::MAX,
                33 => -live::SPAN,
                34 => live::SPAN,
                38 => -55,
                40 => 55,
                _ => 0,
            };
            live::TOP = (live::TOP + inc).clamp(0, live::MAX);
            InvalidateRect(h, null(), 0);
        }
        WM_LBUTTONDOWN if PAGE == 2 || (PAGE == 10 && !library::PLAYING.load(SeqCst)) => {
            let (x, y) = View::window(h).local(b as i16 as i32, (b >> 16) as i16 as i32);
            if live::lookup(x, y) == 119 {
                live::DRAG = true;
                SetCapture(h);
                live::scroll(y);
                InvalidateRect(h, null(), 0);
            }
        }
        WM_CAPTURECHANGED => live::DRAG = false,
        WM_LBUTTONUP => {
            cancel_hover(h);
            if library::PLAYING.load(SeqCst)&&!update::visible()&&library::video_click(h,b){return 0;}
            if live::DRAG {
                live::DRAG = false;
                ReleaseCapture();
                return 0;
            }
            let (x, y) = View::window(h).local(b as i16 as i32, (b >> 16) as i16 as i32);
            if !EDIT.is_null() && FIELD!=166 {
                apply(h, false)
            }
            let id = HITS.with(|m| {
                m.borrow()
                    .iter()
                    .rev()
                    .find(|&&(l, t, r, b, _)| x >= l && x < r && y >= t && y < b)
                    .map(|v| v.4)
            });
            if !EDIT.is_null() && FIELD==166 && !matches!(id,Some(169|176)) {
                if id==Some(167) {apply(h,true)} else { SetFocus(EDIT); return 0; }
            }
            if id == Some(133) {
                library::control(133, x);
                InvalidateRect(h, null(), 0);
                return 0;
            }
            if id == Some(87) {
                studio::split(x)
            }
            if let Some(i) = id {
                let loc=Location::current();
                let before = (PAGE, live::SETTINGS, library::PLAYING.load(SeqCst));
                if let Err(e) = click(h, i) {
                    msg(h, &e.to_string(), false);
                } else if !before.2
                    && !library::PLAYING.load(SeqCst)
                    && (before.0 != PAGE
                        || before.1 != live::SETTINGS
                        || matches!(i, 141 | 2_000_000..=2_999_999))
                {
                    start_transition(h);
                }
                if !library::PLAYING.load(SeqCst){loc.remember();}
                InvalidateRect(h, null(), 0);
            }
        }
        0x02a3 => {
            seek::hide();
            leave_menu(h);
            live::HOVER = -1;
            InvalidateRect(h, null(), 0);
        }
        WM_MOUSEMOVE => {
            let v = View::window(h);
            let (x, y) = v.local(b as i16 as i32, (b >> 16) as i16 as i32);
            let open = PEEK.load(SeqCst);
            let width = if open { 205 } else { 58 };
            if v.side != 58
                || x < v.left
                || x >= v.left + width
                || y < v.top
                || y >= v.top + v.full_height
            {
                leave_menu(h);
            } else if open {
                cancel_leave(h);
            } else if !open
                && a & 1 == 0
                && !live::DRAG
                && EDIT.is_null()
                && !MENU_ARMED.swap(true, SeqCst)
            {
                if SetTimer(h, MENU_TIMER, MENU_DELAY, None) == 0 {
                    MENU_ARMED.store(false, SeqCst);
                }
            }
            let (mx,my)=(x,y);
            if library::PLAYING.load(SeqCst){seek::track(h);}
            if live::DRAG {
                live::scroll(my);
                InvalidateRect(h, null(), 0);
                return 0;
            }
            if PAGE == 0 || live::lookup(mx, my) != live::HOVER {
                InvalidateRect(h, null(), 0);
            }
            let mut ev = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as _,
                dwFlags: TME_LEAVE,
                hwndTrack: h,
                dwHoverTime: 0,
            };
            TrackMouseEvent(&mut ev);
            if PAGE == 7 && a & 1 != 0 {
                studio::split(mx)
            }
            let (x, y) = View::window(h).local(b as i16 as i32, (b >> 16) as i16 as i32);
            if HITS.with(|m| {
                m.borrow()
                    .iter()
                    .any(|&(l, t, r, b, _)| x >= l && x < r && y >= t && y < b)
            }) {
                SetCursor(LoadCursorW(null_mut(), IDC_HAND));
            }
        }
        WM_SHOWWINDOW if a == 0 => {
            seek::hide();
            live::clear_hover(h);
            return DefWindowProcW(h, m, a, b);
        }
        WM_SIZE if a == SIZE_MINIMIZED as usize => {
            cancel_hover(h);
            cancel_leave(h);
            live::clear_hover(h);
            stop_transition(h);
            stop_slide(h);
            PEEK.store(false, SeqCst);
            library::close();
            ShowWindow(h, SW_HIDE);
        }
        WM_SIZE => {
            seek::hide();
            cancel_hover(h);
            cancel_leave(h);
            live::clear_hover(h);
            stop_transition(h);
            stop_slide(h);
            PEEK.store(false, SeqCst);
            library::resize(h);
            position_editor(h);
            InvalidateRect(h, null(), 0);
        }
        x if x == WM_APP + 8 => {
            let action = match b as u32 {
                WM_LBUTTONUP => 1,
                WM_RBUTTONUP => {
                    let menu = CreatePopupMenu();
                    AppendMenuW(menu, MF_STRING, 1, w("Open BitWise Video").as_ptr());
                    let label = if PAUSE.load(SeqCst) {
                        "Resume conversions"
                    } else {
                        "Pause conversions"
                    };
                    AppendMenuW(menu, MF_STRING, 3, w(label).as_ptr());
                    AppendMenuW(menu, MF_SEPARATOR, 0, null());
                    AppendMenuW(menu, MF_STRING, 2, w("Exit BitWise Video").as_ptr());
                    let mut pt: POINT = zeroed();
                    GetCursorPos(&mut pt);
                    SetForegroundWindow(h);
                    let choice = popup::show(
                        menu,
                        TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
                        pt.x,
                        pt.y,
                        0,
                        h,
                        null(),
                    );
                    
                    PostMessageW(h, WM_NULL, 0, 0);
                    choice
                }
                _ => 0,
            };
            if action == 1 {
                ShowWindow(h, SW_RESTORE);
                SetForegroundWindow(h);
            }
            if action == 3 {
                let _ = click(h, 50);
                InvalidateRect(h, null(), 0);
            }
            if action == 2 {
                if export::busy() {
                    msg(
                        h,
                        "Please let the video export finish before exiting.",
                        false,
                    );
                    return 0;
                }
                let busy = state().lock().unwrap().active.is_some() || studio::TASK.load(SeqCst);
                if busy {
                    ShowWindow(h, SW_RESTORE);
                    SetForegroundWindow(h);
                }
                if !busy || msg(h, "Stop the active job and exit BitWise Video?", true) {
                    EXIT.store(true, SeqCst);
                    if !busy {
                        DestroyWindow(h);
                    }
                }
            }
        }
        WM_CLOSE => {
            ShowWindow(h, SW_MINIMIZE);
        }
        WM_DESTROY => {
            live::clear_hover(h);
            stop_transition(h);
            cancel_leave(h);
            library::close();
            tray(h, NIM_DELETE);
            PostQuitMessage(0);
        }
        _ => return DefWindowProcW(h, m, a, b),
    }
    0
}
unsafe fn ui() {
    let title = w("BitWise Video");
    let class = w(
        if cfg!(debug_assertions) && std::env::args().any(|x| x == "--render") {
            "BitWiseRender"
        } else {
            "BitWiseVideo01"
        },
    );
    let video_arg = playback::argument();
    let other = FindWindowW(class.as_ptr(), null());
    if !other.is_null() {
        ShowWindow(other, SW_RESTORE);
        SetForegroundWindow(other);
        if let Some(path) = video_arg {
            playback::forward(other, &path)
        }
        return;
    }
    let inst = GetModuleHandleW(null());
    let mut wc: WNDCLASSW = zeroed();
    wc.lpfnWndProc = Some(wnd);
    wc.hInstance = inst;
    wc.lpszClassName = class.as_ptr();
    wc.hIcon = brand();
    wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
    RegisterClassW(&wc);
    let style = WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN;
    let mut r = RECT {
        left: 0,
        top: 0,
        right: 1060,
        bottom: 690,
    };
    let dpi = GetDpiForSystem();
    r.right = r.right * dpi as i32 / 96;
    r.bottom = r.bottom * dpi as i32 / 96;
    AdjustWindowRectExForDpi(&mut r, style, 0, 0, dpi);
    let h = CreateWindowExW(
        0,
        class.as_ptr(),
        title.as_ptr(),
        style,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        r.right - r.left,
        r.bottom - r.top,
        null_mut(),
        null_mut(),
        inst,
        null(),
    );
    if h.is_null() {
        return;
    }
    SendMessageW(h, WM_SETICON, ICON_BIG as usize, brand() as isize);
    let small = embedded_icon(GetSystemMetrics(SM_CXSMICON));
    SendMessageW(h, WM_SETICON, ICON_SMALL as usize, if small.is_null() { brand() } else { small } as isize);
    style_caption(h);
    live::LIST = state().lock().unwrap().d.list_view;

    if cfg!(debug_assertions) && std::env::args().any(|x| x == "--render") {
        if let (Ok(a), Ok(b)) = (std::env::var("BW_WIDTH"), std::env::var("BW_HEIGHT")) {
            MoveWindow(h, 0, 0, a.parse().unwrap(), b.parse().unwrap(), 0);
        }
        for i in 0..11 {
            PAGE = i;
            paint(h)
        }
        return;
    }
    tray(h, NIM_ADD);
    SetTimer(h, TRAY_TIMER, 1000, None);
    if std::env::args().any(|x| x == "--live") {
        PAGE = 1
    }
    SetTimer(h, 1, if PAGE == 1 { 500 } else { 1500 }, None);
    thread::spawn(live::fetch);
    thread::spawn(live::previews);
    update::schedule();
    if !std::env::args().any(|x| x == "--tray" || x == "--updated") {
        ShowWindow(h, SW_SHOW);
    }
    DragAcceptFiles(h, 1);
    if let Some(path) = video_arg {
        playback::show(h, &path)
    }
    thread::spawn(|| monitor());
    let upgrade = {
        let s = state().lock().unwrap();
        s.d.auto_bench && s.d.hardware != lab::hardware()
    };
    if upgrade {
        let _ = studio::click_tool(h, 71);
    }
    thread::spawn(worker);
    thread::spawn(watch);
    let mut m = zeroed();
    while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
        if !EDIT.is_null() && m.message == WM_KEYDOWN && (m.wParam==27 || m.wParam==13 && FIELD!=166) {
            apply(h, m.wParam == 27);
            continue;
        }
        TranslateMessage(&m);
        DispatchMessageW(&m);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filters() {
        assert!(isvideo("COD.MP4"));
        assert!(!isvideo("cod.bitwise.AV1.mp4"));
        assert!(!isvideo("a.bitwise-29.mp4"));
        assert!(!isvideo("photo.jpg"));
    }
    #[test]
    fn collision() {
        let p = std::env::temp_dir().join(format!("bw-test-{}-collision", std::process::id()));
        fs::create_dir(&p).unwrap();
        let a = p.join("a");
        let b = p.join("b");
        fs::write(&a, b"1").unwrap();
        fs::write(&b, b"2").unwrap();
        assert!(move_new(&a.to_string_lossy(), &b).is_err());
        assert_eq!(fs::read(&b).unwrap(), b"2");
        fs::remove_file(&b).unwrap();
        fs::remove_file(&a).unwrap();
        fs::remove_dir(p).unwrap();
    }
    #[test]
    fn recycle_disposable() {
        unsafe {
            CoInitializeEx(null(), COINIT_APARTMENTTHREADED as _);
        }
        let p = std::env::temp_dir().join(format!(
            "BitWise-disposable-{}-{}.txt",
            std::process::id(),
            now()
        ));
        let mut f = fs::File::create_new(&p).unwrap();
        f.write_all(b"BitWise Video recycle test").unwrap();
        drop(f);
        let _guard =
            std::os::windows::fs::OpenOptionsExt::share_mode(fs::OpenOptions::new().read(true), 5)
                .open(&p)
                .unwrap();
        recycle(&p.to_string_lossy()).unwrap();
        assert!(!p.exists());
    }
    #[test]
    fn defaults() {
        let o = Opt::default();
        assert!(!o.recycle);
        assert_eq!(o.audio, 0);
        let d = Data::default();
        assert_eq!(
            serde_json::from_slice::<Data>(&serde_json::to_vec(&d).unwrap())
                .unwrap()
                .jobs
                .len(),
            0
        );
    }
}
