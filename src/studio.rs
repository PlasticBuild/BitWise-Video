use super::*;
pub static TASK: AtomicBool = AtomicBool::new(false);
static VIEW: OnceLock<Mutex<Option<View>>> = OnceLock::new();
fn view() -> &'static Mutex<Option<View>> {
    VIEW.get_or_init(|| Mutex::new(None))
}
struct View {
    pixels: Vec<u8>,
    index: usize,
    split: i32,
    playing: bool,
    zoom: bool,
}
pub fn task<F: FnOnce() -> R<String> + Send + 'static>(f: F) {
    let mut s = state().lock().unwrap();
    if s.active.is_some() || TASK.swap(true, SeqCst) {
        drop(s);
        unsafe {
            msg(
                null_mut(),
                "Wait for the active job to finish before using this tool.",
                false,
            );
        }
        return;
    }
    s.stage = "Waiting for system availability".into();
    STOP.store(false, SeqCst);
    drop(s);
    thread::spawn(move || {
        let text = match wait().and_then(|_| f()) {
            Ok(t) => t,
            Err(e) => format!("Tool stopped: {e}"),
        };
        STOP.store(false, SeqCst);
        TASK.store(false, SeqCst);
        stage("");
        if !text.is_empty() && !EXIT.load(SeqCst) {
            unsafe {
                msg(null_mut(), &text, false);
            }
        }
    });
}
pub fn compare(paths: Vec<String>) {
    if paths.len() != 2 {
        return;
    }
    task(move || load_preview(&paths))
}
pub fn load_preview(paths: &[String]) -> R<String> {
    stage("Loading synchronized comparison");
    let d = duration(&probe(&paths[0], false)?)?.min(duration(&probe(&paths[1], false)?)?);
    let s = (d / 2. - 1.5).max(0.).to_string();
    let tmp = Temp(
        home()
            .join(format!("preview-{}-{}.bgr", std::process::id(), now()))
            .to_string_lossy()
            .into(),
    );
    run(0,&["-ss",&s,"-i",&paths[0],"-ss",&s,"-i",&paths[1],"-t","3","-filter_complex","[0:v]setpts=PTS-STARTPTS,fps=12,scale=720:404:force_original_aspect_ratio=decrease,pad=720:404:(ow-iw)/2:(oh-ih)/2,format=bgr24[l];[1:v]setpts=PTS-STARTPTS,fps=12,scale=720:404:force_original_aspect_ratio=decrease,pad=720:404:(ow-iw)/2:(oh-ih)/2,format=bgr24[r];[l][r]vstack=shortest=1","-frames:v","36","-f","rawvideo",&tmp.0])?;
    let pixels = fs::read(&tmp.0)?;
    if pixels.len() < FRAME {
        return Err("No paired frames".into());
    }
    *view().lock().unwrap() = Some(View {
        pixels,
        index: 0,
        split: 360,
        playing: true,
        zoom: false,
    });
    Ok(String::new())
}
const FRAME: usize = 720 * 404 * 6;
pub unsafe fn draw(c: &Canvas, d: &Data) {
    if PAGE == 7 {
        let mut lock = view().lock().unwrap();
        if let Some(v) = lock.as_mut() {
            let n = v.pixels.len() / FRAME;
            let mut info: BITMAPINFO = zeroed();
            info.bmiHeader.biSize = 40;
            info.bmiHeader.biWidth = 720;
            info.bmiHeader.biHeight = -404;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 24;
            let index = v.index;
            let split = v.split;
            let z = if v.zoom { 2 } else { 1 };
            for (i, (x, width)) in [(0, split), (split, 720 - split)].iter().enumerate() {
                if *width > 0 {
                    StretchDIBits(
                        c.dc,
                        270 + x,
                        103,
                        *width,
                        404,
                        360 - (360 - x) / z,
                        202 - 202 / z,
                        (*width / z).max(1),
                        404 / z,
                        v.pixels.as_ptr().add(index * FRAME + i * FRAME / 2) as _,
                        &info,
                        DIB_RGB_COLORS,
                        SRCCOPY,
                    );
                }
            }
            c.rect(270 + split, 103, 2, 404, MINT, 0);
            hit(270, 103, 720, 404, 87);
            c.button(
                270,
                531,
                100,
                if v.playing { "Pause" } else { "Play" },
                true,
                83,
            );
            c.button(381, 531, 96, "Step", false, 84);
            c.button(
                489,
                531,
                106,
                if v.zoom { "Fit" } else { "2x view" },
                false,
                85,
            );
            c.button(607, 531, 109, "Unload", false, 86);
            c.text(
                741,
                536,
                243,
                14,
                DIM,
                &format!("Frame {} of {}   /   12 fps", index + 1, n),
                false,
            );
            if v.playing && !blocked_no_lock() {
                v.index = (v.index + 1) % n;
            }
        } else {
            c.rect(238, 111, 787, 193, PANEL, 22);
            c.text(
                260,
                135,
                730,
                19,
                FG,
                "Inspect two versions of the same clip",
                true,
            );
            c.text(260,180,730,15,DIM,"Select the original first and the export second. Playback loops around the midpoint.",false);
            c.button(260, 228, 197, "Choose both files", true, 82)
        }
        return;
    }
    let o = &d.opt;
    let panels = [
        ("Hardware", "Benchmark", 71),
        ("Library", "Storage report", 72),
        ("Game clips", "Replay matches", 73),
        (
            "Adaptive bitrate",
            if o.adaptive { "Enabled" } else { "Disabled" },
            74,
        ),
        (
            "Power preference",
            if o.economy {
                "Faster encodes"
            } else {
                "Smallest file"
            },
            75,
        ),
        (
            "Recovery",
            if o.retain == 0 {
                "Recycle directly"
            } else {
                "Hold originals"
            },
            76,
        ),
        ("Temperature limit", "NVIDIA GPU", 77),
        ("Energy estimate", "System power", 78),
        (
            "Hardware changes",
            if d.auto_bench {
                "Retest enabled"
            } else {
                "Retest off"
            },
            79,
        ),
        ("Folder estimate", "Dry run", 80),
        ("Recovery files", "Review / restore", 81),
        ("Diagnostics", "Last benchmark", 88),
    ];
    for (i, (label, value, id)) in panels.iter().enumerate() {
        let x = 238 + (i as i32 % 3) * 266;
        let y = 105 + i as i32 / 3 * 101;
        c.rect(x, y, 255, 88, PANEL, 16);
        c.text(x + 16, y + 10, 226, 14, DIM, label, false);
        let t = match id {
            76 if o.retain > 0 => format!("{} days", o.retain),
            77 => format!(
                "{} °C  /  {}",
                d.thermal,
                if TEMP.load(SeqCst) > 0 {
                    format!("{} °C now", TEMP.load(SeqCst))
                } else {
                    "no reading".into()
                }
            ),
            78 => format!("{} W", d.watts),
            _ => value.to_string(),
        };
        c.text(x + 16, y + 39, 228, 18, MINT, &t, true);
        hit(x, y, 255, 88, *id)
    }
    c.text(
        238,
        521,
        784,
        14,
        DIM,
        "Adaptive, power and recovery preferences apply to new jobs and watch rules.",
        false,
    );
    c.text(238,549,784,14,DIM,"Recovery only applies when replacement is enabled. Expired, unchanged backups go to the Recycle Bin.",false);
}
fn blocked_no_lock() -> bool {
    PAUSE.load(SeqCst)
}
pub static TEMP: AtomicU32 = AtomicU32::new(0);
pub fn split(x: i32) {
    if let Some(v) = view().lock().unwrap().as_mut() {
        v.split = (x - 270).clamp(0, 720)
    }
}
pub fn unload() {
    *view().lock().unwrap() = None
}
pub unsafe fn click_tool(h: HWND, id: i32) -> R<()> {
    match id {
        71 => task(|| {
            let report = lab::bench()?;
            let mut s = state().lock().unwrap();
            s.d.hardware = lab::hardware();
            save(&mut s);
            Ok(report)
        }),
        72 => {
            let t = lab::stats(&state().lock().unwrap().d);
            lab::doc("Lifetime.txt", &t)?
        }
        73 => {
            let paths = pick(h, false)?;
            if !(2..=50).contains(&paths.len()) {
                return Err(
                    "Select 2 to 50 clips. Matching is limited to the first 15 minutes per clip."
                        .into(),
                );
            }
            task(move || {
                lab::replays(paths)?;
                Ok(String::new())
            })
        }
        74..=79 => {
            let mut s = state().lock().unwrap();
            let d = &mut s.d;
            match id {
                74 => d.opt.adaptive = !d.opt.adaptive,
                75 => d.opt.economy = !d.opt.economy,
                76 => {
                    d.opt.retain = match d.opt.retain {
                        0 => 7,
                        7 => 14,
                        14 => 30,
                        _ => 0,
                    }
                }
                77 => {
                    d.thermal = match d.thermal {
                        85 => 80,
                        80 => 75,
                        75 => 70,
                        _ => 85,
                    }
                }
                78 => {
                    d.watts = match d.watts {
                        150 => 200,
                        200 => 300,
                        300 => 400,
                        400 => 75,
                        _ => 150,
                    }
                }
                _ => {
                    d.auto_bench = !d.auto_bench;
                    d.hardware = lab::hardware()
                }
            }
            save(&mut s)
        }
        80 => {
            let paths = pick(h, true)?;
            if let Some(p) = paths.first() {
                let mut list = vec![];
                let mut o = state().lock().unwrap().d.opt.clone();
                o.recycle = false;
                files(p, o.recursive, &mut list);
                queue(list, o, "Analyze", false);
                PAGE = 2;
            }
        }
        81 => {
            let jobs: Vec<_> = state()
                .lock()
                .unwrap()
                .d
                .jobs
                .iter()
                .enumerate()
                .filter(|(_, j)| !j.backup.is_empty())
                .map(|(i, j)| (i, j.clone()))
                .collect();
            if jobs.is_empty() {
                msg(h,"No retained originals. Directly recycled files are available through History > Recycle Bin.",false);
            }
            for (i, j) in jobs {
                if msg(h,&format!("Restore {} alongside its export? This moves the held original to a new filename. Retention: {} days.",name(&j.path),j.opt.retain),true){let restored=PathBuf::from(format!("{}.restored.{}",j.path,Path::new(&j.path).extension().unwrap_or_default().to_string_lossy()));
if hash(&j.backup)?!=j.checksum{return Err("Backup has changed".into())}
move_new(&j.backup,&restored)?;let mut s=state().lock().unwrap();s.d.jobs[i].backup.clear();s.d.seen.push(key(&restored.to_string_lossy())?);save(&mut s);break}
            }
        }
        82 => {
            let a = pick(h, false)?;
            if a.len() == 1 {
                let b = pick(h, false)?;
                if b.len() == 1 {
                    compare(vec![a[0].clone(), b[0].clone()])
                }
            }
        }
        83..=86 => {
            let mut lock = view().lock().unwrap();
            if let Some(v) = lock.as_mut() {
                match id {
                    83 => v.playing = !v.playing,
                    84 => {
                        v.playing = false;
                        v.index = (v.index + 1) % (v.pixels.len() / FRAME)
                    }
                    85 => v.zoom = !v.zoom,
                    _ => *lock = None,
                }
            }
        }
        88 => {
            let p = home().join("Benchmark.txt");
            if p.exists() {
                lab::doc("Benchmark view.txt", &fs::read_to_string(p)?)?
            } else {
                msg(h, "Run Benchmark first.", false);
            }
        }
        _ => (),
    }
    Ok(())
}

pub unsafe fn advanced(c: &Canvas, d: &Data) {
    let o = &d.opt;
    for (i, (label, value)) in [
        (
            "Constant quality   /   1–51 overrides bitrate   /   lower is higher quality",
            if o.crf == 0 {
                "Off".into()
            } else {
                format!("CRF or NVENC CQ {}", o.crf)
            },
        ),
        (
            "Maximum output size   /   MB   /   reject larger files",
            if o.limit == 0 {
                "Off".into()
            } else {
                o.limit.to_string()
            },
        ),
        (
            "Keyframe interval   /   frames",
            if o.gop == 0 {
                "Encoder default".into()
            } else {
                o.gop.to_string()
            },
        ),
        (
            "Gameplay HUD bands   /   minimum SSIM × 100",
            o.hud.to_string(),
        ),
        (
            "10-bit HDR   /   export alongside original only",
            if o.hdr {
                "Allow tagged HDR".into()
            } else {
                "Skip HDR".into()
            },
        ),
    ]
    .iter()
    .enumerate()
    {
        let y = 106 + 86 * i as i32;
        c.rect(238, y, 787, 77, PANEL, 16);
        c.text(256, y + 6, 741, 14, DIM, label, false);
        c.text(256, y + 32, 725, 17, MINT, value, true);
        hit(238, y, 787, 77, 90 + i as i32)
    }
    c.button(
        238,
        548,
        240,
        &if o.height == 0 {
            "Original resolution".to_string()
        } else {
            format!("Limit to {}p", o.height)
        },
        false,
        95,
    );
    c.button(
        489,
        548,
        219,
        &if o.fps == 0 {
            "Original frame rate".to_string()
        } else {
            format!("Limit to {} fps", o.fps)
        },
        false,
        96,
    );
    c.text(
        719,
        551,
        290,
        13,
        DIM,
        "Resized exports keep the source.",
        false,
    );
}
