use super::*;
use std::collections::{BTreeSet, HashSet};
pub static OPEN: AtomicBool = AtomicBool::new(false);
static BUSY: AtomicBool = AtomicBool::new(false);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static PENDING: Mutex<Option<(String, Vec<Cut>)>> = Mutex::new(None);
const TYPES: [&str; 5] = ["Mixed", "Headshots", "Kills", "Multi-kills", "Awards"];
#[derive(Default)]
struct Selection {
    game: String,
    kind: usize,
    page: usize,
    preview: Vec<Cut>,
    games: Vec<String>,
}
thread_local! {static PICK:std::cell::RefCell<Selection>=Default::default();}
#[derive(Clone)]
pub struct Cut {
    path: String,
    start: f64,
    end: f64,
    label: String,
    identity: String,
}
fn game(path: &str) -> String {
    let n = name(path);
    lab::game_title(path)
        .or_else(|| {
            n.split_once("__")
                .map(|(s, _)| s.trim())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or("Other recordings")
        .to_owned()
}
fn matches(kind: usize, s: &str) -> bool {
    let head = s.starts_with("Headshot");
    let multi = hud::Report::multi(s) > 0;
    match kind {
        1 => head,
        2 => s == "Kill" || head || multi,
        3 => multi,
        4 => hud::Report::award(s),
        _ => !hud::Report::notice(s),
    }
}
fn cuts(path: &str, length: f64, identity: &str, r: &hud::Report, kind: usize) -> Vec<Cut> {
    let mut cuts: Vec<Cut> = vec![];
    for (tick, s) in &r.events {
        if !matches(kind, s) {
            continue;
        }
        let t = *tick as f64 / 2.;
        let start = (t - 3.).max(0.);
        let end = (t + 2.).min(length);
        if end <= start {
            continue;
        }
        if let Some(last) = cuts.last_mut().filter(|p| start <= p.end) {
            last.end = last.end.max(end);
            if hud::Report::multi(s) > hud::Report::multi(&last.label) {
                last.label = s.clone()
            }
        } else {
            cuts.push(Cut {
                path: path.into(),
                identity: identity.into(),
                start,
                end,
                label: s.clone(),
            });
        }
    }
    cuts
}
thread_local! {static HOME_GAME:std::cell::RefCell<Option<String>>=Default::default();}
pub unsafe fn home_row(c: &Canvas, d: &Data, v: View) {
    let cfg = review::snapshot();
    let map = review::results().lock().unwrap();
    let mut seen = HashSet::new();
    let mut top = vec![];
    let (mut clips, mut kills, mut deaths, mut fired, mut hits) = (0, 0, 0, 0, 0);
    let selected = HOME_GAME.with(|g| g.borrow().clone());
    let mut checked = 0;
    for (i, j) in d
        .jobs
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, j)| library::included(j))
    {
        let f = cfg.flags(&j.output);
        if f == 0 || selected.as_ref().is_some_and(|g| *g != game(&j.output)) || !seen.insert(j.output.to_lowercase()) {
            continue;
        }
        if f & 4 != 0 {
            clips += 1;
        }
        let Some(m) = map.get(&j.output) else {
            continue;
        };
        if let Some(r) = m.report(f).filter(|r| r.gameplay_checked) {
            checked += 1;
            kills += r.kills();
            deaths += r.deaths.len();
            if let Some(s) = r.shots {
                fired += s.fired;
                hits += s.hits;
            }
        }
        let rank = m.points(f);
        if f & 8 != 0 && rank >= 45 {
            top.push((rank, i, m, f))
        }
    }
    let dx = v.extra;
    let y = 519 + v.tall;
    let width = 787 + dx;
    c.rect(238, 193, width, 76, 0x102435, 15);
    c.text(433, 194, width - 206, 12, MINT, "Recorded clips only   •   Estimated stats from analyzed footage", true);
    c.button(247, 198, 160, &format!("{}   ▾", selected.as_deref().unwrap_or("All games")), false, 189);
    c.text(
        254,
        237,
        166,
        13,
        DIM,
        &format!("{checked} / {clips} analyzed"),
        false,
    );
    for (i, (label, num)) in [
        (
            "Kills",
            if checked > 0 {
                kills.to_string()
            } else {
                "—".into()
            },
        ),
        (
            "Deaths",
            if checked > 0 {
                deaths.to_string()
            } else {
                "—".into()
            },
        ),
        (
            "Shots fired",
            if fired > 0 {
                fired.to_string()
            } else {
                "—".into()
            },
        ),
        (
            "Hits",
            if fired > 0 {
                hits.to_string()
            } else {
                "—".into()
            },
        ),
        (
            "Accuracy",
            if fired >= 5 && hits > 0 {
                format!("~{:.1}%", 100. * hits as f64 / fired as f64)
            } else {
                "—".into()
            },
        ),
    ]
    .iter()
    .enumerate()
    {
        let w = (width - 179) / 5;
        let x = 417 + i as i32 * w;
        c.rect(x, 216, 1, 44, LINE, 0);
        c.text(x + 16, 212, w - 19, 13, DIM, label, false);
        c.text(x + 16, 232, w - 19, 21, FG, num, true);
    }
    top.sort_by_key(|(rank, i, _, _)| std::cmp::Reverse((*rank, *i)));
    top.truncate(18);
    if top.is_empty() {
        if selected.is_some() {
            c.text(254, y + 20, 420, 15, DIM, "No highlights for this game yet", false);
        } else {
            c.button(238, y + 13, 207, "Open Clip Review", false, 188);
        }
        return;
    }
    let start = (now() / 10) as usize % top.len();
    c.text(239, y + 8, 101, 14, MINT, "AI picks", true);
    c.text(239, y + 32, 101, 12, DIM, "Rotating", false);
    let w = (width - 80) / 3;
    for slot in 0..3.min(top.len()) {
        let (_, idx, m, f) = top[(start + slot) % top.len()];
        let mut j = d.jobs[idx].clone();
        j.key = format!("library:{}:{}", j.time, j.output);
        let x = 327 + slot as i32 * w;
        c.rect(x, y, w - 9, 69, PANEL, 14);
        live::picture(c, &j, x + 6, y + 11, 77, 47, m.peak as u32);
        let title = if f & 2 != 0 && !m.title.is_empty() {
            m.title.clone()
        } else {
            name(&j.output)
        };
        c.text(x + 90, y + 7, w - 106, 14, FG, &title, true);
        let note = m.report(f).map_or("AI pick".into(), |r| {
            let stats = r.stats().columns();
            let kills = &stats[0].1;
            let awards = &stats[2].1;
            format!(
                "{kills} kill{}  •  {awards} award{}",
                if kills == "1" { "" } else { "s" },
                if awards == "1" { "" } else { "s" }
            )
        });
        c.text(x + 90, y + 34, w - 106, 13, MINT, &note, false);
        hit(x, y, w - 9, 69, 10_000_000 + idx as i32);
    }
}
pub unsafe fn draw(c: &Canvas, d: &Data, v: View) {
    let cfg = review::snapshot();
    let map = review::results().lock().unwrap();
    let mut seen = HashSet::new();
    let mut entries = vec![];
    let mut games = BTreeSet::new();
    for j in d.jobs.iter().rev().filter(|j| library::included(j)) {
        let Some(m) = map.get(&j.output) else {
            continue;
        };
        let flags = cfg.flags(&j.output);
        let Some(r) = m.report(flags) else { continue };
        if r.events.is_empty() || !seen.insert(j.output.to_lowercase()) {
            continue;
        }
        let g = game(&j.output);
        games.insert(g.clone());
        entries.push((g, j, m, r, m.points(flags)));
    }
    entries.sort_by_key(|e| std::cmp::Reverse(e.4));
    let dx = v.extra;
    c.button(238, 103, 147, "‹  Overview", false, 181);
    PICK.with(|p|{
        let mut p=p.borrow_mut();
        if !games.contains(&p.game){p.game=games.first().cloned().unwrap_or_default();}
        p.games=games.into_iter().collect();
        c.button(396,103,255+dx,&format!("{}   ▾",if p.game.is_empty(){"Choose game"}else{&p.game}),false,182);
        c.button(662+dx,103,164,&format!("{}   ▾",TYPES[p.kind]),false,183);
        c.button(837+dx,103,188,if BUSY.load(SeqCst){"Cancel export"}else{"Export MP4"},true,184);
        let mut list=vec![];
        for (g,j,m,r,_) in entries{
            if g==p.game{list.extend(cuts(&j.output,j.seconds,&m.key,r,p.kind));}
        }
        let total:f64=list.iter().map(|c|c.end-c.start).sum();
        let n=list.len();
        if p.page*5>=n{p.page=0;}
        c.text(239,158,765+dx,16,MINT,&format!("{n} scenes   •   {}:{:02}   •   3s before and 2s after   •   Overlapping scenes merged",total as usize/60,total as usize%60),true);
        if n==0{c.text(245,223,755+dx,16,DIM,"No matching events yet. Choose another category or wait for Clip Review.",false);}
        for (slot,cut) in list.iter().skip(p.page*5).take(5).enumerate(){
            let y=197+slot as i32*65;
            c.rect(238,y,786+dx,57,PANEL,12);
            c.text(253,y+13,185,15,MINT,&cut.label,true);
            c.text(441,y+13,335+dx,14,FG,&name(&cut.path),false);
            c.text(784+dx,y+13,110,14,DIM,&format!("{:.1}–{:.1}s",cut.start,cut.end),false);
            c.button(900+dx,y+9,113,"Preview",false,190+slot as i32);
        }
        if p.page>0{c.button(238,539,125,"Previous",false,185);}
        if n>p.page*5+5{c.button(375,539,110,"Next",false,186);}
        c.text(502,545,520+dx,14,DIM,"Exports every matching scene • 1080p H.264 • AAC",false);
        p.preview=list;
    });
}
unsafe fn menu(h: HWND, items: &[String], home: bool) -> Option<usize> {
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return None;
    }
    for (i, label) in items.iter().enumerate() {
        AppendMenuW(
            menu,
            MF_STRING,
            i + 1,
            w(&label.replace('&', "&&")).as_ptr(),
        );
    }
    let mut pt = zeroed();
    if home {
        let selected=HOME_GAME.with(|g|g.borrow().clone());
        let current=selected.and_then(|s|items.iter().position(|item|*item==s)).unwrap_or(0);
        CheckMenuItem(menu,current as u32,MF_BYPOSITION|MF_CHECKED);
        let v=View::window(h);
        pt=POINT{x:v.x+247*v.w/1060,y:v.y+241*v.h/690};
        ClientToScreen(h,&mut pt);
    } else {
        GetCursorPos(&mut pt);
    }
    let choice = popup::show(menu, TPM_RETURNCMD | TPM_NONOTIFY, pt.x, pt.y, 0, h, null());
    
    (choice > 0).then(|| choice as usize - 1)
}
pub unsafe fn action(h: HWND, id: i32) -> R<()> {
    match id {
        189 => {
            let games: BTreeSet<_> = state().lock().unwrap().d.jobs.iter()
                .filter(|j| library::included(j)).map(|j| game(&j.output)).collect();
            let mut options = vec!["All games".to_string()];
            options.extend(games);
            if let Some(i) = menu(h, &options, id==189) {
                HOME_GAME.with(|g| *g.borrow_mut() = (i > 0).then(|| options[i].clone()));
            }
        }
        180 => OPEN.store(true, SeqCst),
        181 => OPEN.store(false, SeqCst),
        182 | 183 => {
            let options = if id == 182 {
                PICK.with(|p| p.borrow().games.clone())
            } else {
                TYPES.iter().map(|s| s.to_string()).collect()
            };
            if let Some(i) = menu(h, &options, id==189) {
                PICK.with(|p| {
                    let mut p = p.borrow_mut();
                    if id == 182 {
                        p.game = options[i].clone()
                    } else {
                        p.kind = i
                    }
                    p.page = 0;
                })
            }
        }
        184 => {
            if BUSY.load(SeqCst) {
                let mut pending = PENDING.lock().unwrap();
                if pending.take().is_some() {
                    BUSY.store(false, SeqCst);
                } else if ACTIVE.load(SeqCst) {
                    STOP.store(true, SeqCst);
                }
                return Ok(());
            }
            let (title, list) = PICK.with(|p| {
                let p = p.borrow();
                (
                    format!("{} - {} montage.mp4", p.game, TYPES[p.kind]),
                    p.preview.clone(),
                )
            });
            if list.is_empty() {
                return Err("No matching events to export.".into());
            }
            let Some(dest) = export::destination(h, Path::new(&title))? else {
                return Ok(());
            };
            let path = Path::new(&dest);
            if !path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("mp4"))
                || path.try_exists()?
            {
                return Err("Choose a new MP4 filename.".into());
            }
            if source_rule(&state().lock().unwrap().d.rules, &dest).is_some() {
                return Err(
                    "Save the montage outside watched folders to avoid automatic conversion."
                        .into(),
                );
            }
            BUSY.store(true, SeqCst);
            *PENDING.lock().unwrap() = Some((dest, list));
        }
        185 | 186 => PICK.with(|p| {
            let mut p = p.borrow_mut();
            p.page = if id == 185 {
                p.page.saturating_sub(1)
            } else {
                p.page + 1
            };
        }),
        187 => {
            let labels = [
                "Add videos",
                "Analyze codecs",
                "Watch folders",
                "View history",
                "Clip Review",
            ]
            .map(String::from);
            if let Some(i) = menu(h, &labels, false) {
                click(h, [10, 12, 3, 4, 188][i])?
            }
        }
        188 => {
            click(h, 118)?;
            click(h, 154)?;
        }
        190..=194 => {
            let cut = PICK
                .with(|p| {
                    let p = p.borrow();
                    p.preview.get(p.page * 5 + (id - 190) as usize).cloned()
                })
                .ok_or("Scene unavailable")?;
            if key(&cut.path)? != cut.identity {
                return Err("Source video has changed.".into());
            }
            playback::play_from(h, &cut.path, cut.start.floor() as usize)?;
            library::preview_until(cut.end);
        }
        _ => {}
    }
    Ok(())
}
pub fn take() -> Option<(String, Vec<Cut>)> {
    let mut pending = PENDING.lock().unwrap();
    let job = pending.take()?;
    STOP.store(false, SeqCst);
    studio::TASK.store(true, SeqCst);
    ACTIVE.store(true, SeqCst);
    Some(job)
}
pub fn execute((dest, cuts): (String, Vec<Cut>)) {
    let result = render(&dest, &cuts);
    ACTIVE.store(false, SeqCst);
    BUSY.store(false, SeqCst);
    STOP.store(false, SeqCst);
    stage("");
    studio::TASK.store(false, SeqCst);
    if !EXIT.load(SeqCst) {
        let text = match result {
            Ok(()) => format!("Montage saved to {dest}"),
            Err(e) => format!("Montage stopped. {e}"),
        };
        thread::spawn(move || unsafe {
            msg(null_mut(), &text, false);
        });
    }
}
fn render(dest: &str, cuts: &[Cut]) -> R<()> {
    let output = Path::new(dest);
    if cuts.is_empty() || output.try_exists()? {
        return Err("Choose a new filename and at least one scene.".into());
    }
    let dir = output.with_file_name(format!(".bitwise-montage-{}-{}", std::process::id(), now()));
    fs::create_dir(&dir)?;
    let mut owned = vec![];
    let result = (|| -> R<()> {
        let mut manifest = String::new();
        let mut expected = 0.;
        for (i, cut) in cuts.iter().enumerate() {
            wait()?;
            stage(format!("Montage   •   {} / {}", i + 1, cuts.len()));
            if key(&cut.path)? != cut.identity {
                return Err("A source has changed. Refresh Clip Review.".into());
            }
            let meta = probe(&cut.path, false)?;
            let audio = meta["streams"]
                .as_array()
                .is_some_and(|a| a.iter().any(|s| s["codec_type"] == "audio"));
            let file = format!("part{i}.mp4");
            let part = dir.join(&file);
            let len = cut.end - cut.start;
            if !len.is_finite() || len <= 0. || len > 181. {
                return Err("Invalid scene length".into());
            }
            expected += len;
            let start = cut.start.to_string();
            let seconds = len.to_string();
            let path = part.to_str().ok_or("Invalid output path")?;
            let mut args: Vec<&str> = vec![
                "-threads",
                "2",
                "-filter_threads",
                "1",
                "-ss",
                &start,
                "-i",
                &cut.path,
            ];
            if !audio {
                args.extend(["-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo"])
            }
            args.extend(["-t",&seconds,"-map","0:v:0","-map",if audio{"0:a:0"}else{"1:a:0"},"-vf","scale=1920:1080:force_original_aspect_ratio=decrease:force_divisible_by=2,pad=1920:1080:(ow-iw)/2:(oh-ih)/2,setsar=1,fps=60,format=yuv420p","-af","aresample=48000:async=1:first_pts=0,apad","-c:v","libx264","-preset","veryfast","-crf","19","-threads","3","-c:a","aac","-ar","48000","-ac","2","-b:a","160k","-map_metadata","-1",path]);
            owned.push(part.clone());
            run(0, &args)?;
            manifest.push_str(&format!("file '{file}'\n"));
        }
        stage("Joining montage");
        let list = dir.join("parts.txt");
        let merged = dir.join("finished.mp4");
        owned.extend([list.clone(), merged.clone()]);
        fs::write(&list, manifest)?;
        let out = merged.to_str().ok_or("Invalid output path")?;
        run(
            0,
            &[
                "-f",
                "concat",
                "-safe",
                "1",
                "-i",
                list.to_str().ok_or("Invalid path")?,
                "-c",
                "copy",
                "-movflags",
                "+faststart",
                "-t",
                &(expected + cuts.len() as f64 * 0.05 + 1.).to_string(),
                out,
            ],
        )?;
        let meta = probe(out, false)?;
        if video(&meta)?["codec_name"] != "h264"
            || (duration(&meta)? - expected).abs() > 0.3 + 0.05 * cuts.len() as f64
        {
            return Err("Montage verification failed".into());
        }
        wait()?;
        move_new(out, output)
    })();
    for file in owned {
        let _ = fs::remove_file(file);
    }
    let _ = fs::remove_dir(dir);
    result
}
#[cfg(test)]
pub fn check() {
    let report = hud::Report {
        events: vec![
            (10, "Kill".into()),
            (12, "Headshot".into()),
            (13, "Double kill".into()),
            (33, "Revenge".into()),
        ],
        ..Default::default()
    };
    let list = cuts("clip", 20., "", &report, 0);
    assert_eq!(list.len(), 2);
    assert_eq!((list[0].start, list[0].end), (2., 8.5));
    assert!(
        matches(1, "Headshot ×2")
            && matches(2, "Triple kill")
            && matches(3, "Double kill")
            && !matches(4, "Kill")
    );
    if let Ok(path) = std::env::var("BITWISE_MONTAGE_TEST") {
        STATE.get_or_init(Default::default);
        let dest =
            std::env::temp_dir().join(format!("bitwise-cut-{}-{}.mp4", std::process::id(), now()));
        let list = cuts(&path, 20., &key(&path).unwrap(), &report, 0);
        let out = dest.to_str().unwrap();
        render(out, &list).unwrap();
        assert!(render(out, &list).is_err());
        run(
            0,
            &["-xerror", "-threads", "2", "-i", out, "-f", "null", "-"],
        )
        .unwrap();
        println!(
            "Verified {}-scene montage, {:.2}s",
            list.len(),
            duration(&probe(out, false).unwrap()).unwrap()
        );
        fs::remove_file(dest).unwrap();
    }
}
