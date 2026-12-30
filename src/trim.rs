use super::*;
use std::collections::VecDeque;
mod speed;
pub static RATE:AtomicU32=AtomicU32::new(1);

pub struct Job {
    path: String,
    identity: String,
    dest: String,
    start: i64,
    end: i64,
    auto: bool,
    speed: Option<f64>,
}
static PENDING: Mutex<VecDeque<Job>> = Mutex::new(VecDeque::new());
static MANUAL: AtomicBool = AtomicBool::new(false);
pub fn busy() -> bool {
    MANUAL.load(SeqCst)
}
pub fn bounds(changes: &[f64], partial: bool) -> Option<[i64; 2]> {
    if partial || changes.len() < 29 {
        return None;
    }
    let mut bursts = changes
        .windows(3)
        .enumerate()
        .filter(|(_, w)| w.iter().filter(|&&d| d >= 6.).count() == 3)
        .map(|(i, _)| i as i64);
    let first = bursts.next()?;
    let last = bursts.last().unwrap_or(first);
    Some([first * 1000 / 3, (last + 4) * 1000 / 3])
}
pub fn suggest(motion: Option<[i64; 2]>, events: &[(usize, String)], len: i64) -> Option<[i64; 2]> {
    if !(10000..180000).contains(&len) {
        return None;
    }
    let mut span = motion;
    for (tick, _) in events {
        let t = i64::try_from(*tick).ok()?.checked_mul(500)?;
        if t > len {
            return None;
        }
        let r = span.get_or_insert([t, t]);
        r[0] = r[0].min(t);
        r[1] = r[1].max(t);
    }
    let [mut a, mut b] = span?;
    if a < 0 || a > b || b > len + 500 {
        return None;
    }
    a = (a - 2500).max(0);
    b = (b + 3000).min(len);
    if a < 5000 {
        a = 0
    }
    if len - b < 5000 {
        b = len
    }
    (b - a >= 4000 && (a > 0 || b < len)).then_some([a, b])
}
pub fn auto(path: &str, identity: &str, [start, end]: [i64; 2]) {
    let dest = format!("{path}.bitwise-trim.mp4");
    if Path::new(&dest).exists() {
        return;
    }
    let mut q = PENDING.lock().unwrap();
    if !q.iter().any(|j| j.dest == dest) {
        q.push_back(Job {
            path: path.into(),
            identity: identity.into(),
            dest,
            start,
            end,
            auto: true,
            speed:None,
        });
    }
}
pub unsafe fn manual(h: HWND, path: String, [start, end]: [i64; 2]) -> R<()> {
    enqueue(h,path,start,end,None)
}
pub unsafe fn speed_up(h:HWND,path:String)->R<()>{
    enqueue(h,path,0,0,Some([1.5,2.,4.][RATE.load(SeqCst) as usize]))
}
unsafe fn enqueue(h:HWND,path:String,start:i64,end:i64,speed:Option<f64>)->R<()>{
    if busy() {
        return Err("Another video edit is already queued.".into());
    }
    if speed.is_none() && (start < 0 || end - start < 500) {
        return Err("Select at least half a second.".into());
    }
    let identity = key(&path)?;
    let name = Path::new(&path).with_extension(if speed.is_some(){"quick.mp4"}else{"trim.mp4"});
    let Some(dest) = export::destination(h, &name)? else {
        return Ok(());
    };
    if !dest.to_lowercase().ends_with(".mp4") || Path::new(&dest).try_exists()? {
        return Err("Choose a new MP4 filename.".into());
    }
    if source_rule(&state().lock().unwrap().d.rules, &dest).is_some() {
        return Err("Choose a destination outside watched folders.".into());
    }
    MANUAL.store(true, SeqCst);
    PENDING.lock().unwrap().push_front(Job {
        path,
        identity,
        dest,
        start,
        end,
        speed,
        auto: false,
    });
    Ok(())
}
pub fn take() -> Option<Job> {
    let j = PENDING.lock().unwrap().pop_front()?;
    STOP.store(false, SeqCst);
    studio::TASK.store(true, SeqCst);
    Some(j)
}
pub fn credit(d:&mut Data,identity:&str,path:&str,before:u64,after:u64) {
    let saved=before.saturating_sub(after);
    if saved==0 {return}
    let standalone=if d.jobs.iter().any(|j|done(j)&&j.output.eq_ignore_ascii_case(path)&&j.after==before) {0}else{before};
    let row=d.trims.entry(identity.to_owned()).or_insert((standalone,0));
    row.1=row.1.max(saved);
}
pub fn totals(d:&Data)->(u64,u64){
    d.trims.values().fold((0u64,0u64),|(base,delta),&(b,n)|(base.saturating_add(b),delta.saturating_add(n)))
}
pub unsafe fn page(c:&Canvas,d:&Data) {
    for (y,icon,title,desc,help,label,id) in [
        (102,0xe8c6,"Trim a video","Keep the part you want from one clip.","Seek to each edge and click In or Out. Preview, then save a copy.","Choose video",209),
        (235,0xe8b2,"Build a montage","Combine highlights from one game.","Pick headshots, kills, multi-kills, awards or a mix. Preview before export.","Open montage",207)
    ]{
        c.rect(238,y,786,123,PANEL,20);
        c.rect(258,y+20,56,56,0x123337,14);
        c.glyph(273,y+35,26,MINT,icon);
        c.text(332,y+12,420,21,FG,title,true);
        c.text(332,y+43,455,15,DIM,desc,false);
        c.text(258,y+86,518,14,FG,help,false);
        c.button(800,y+69,202,label,true,id);
        if id==209 {c.button(800,y+16,202,"Auto trim settings",false,210);}
        else {c.button(800,y+16,202,"Review events",false,211);}
    }
    let (_,delta)=totals(d);
    c.rect(238,368,786,139,PANEL,18);
    c.rect(258,383,56,56,0x123337,14);
    c.glyph(273,398,26,MINT,0xe76c);
    c.text(332,379,455,21,FG,"Speed up quiet parts",true);
    c.text(332,412,660,14,DIM,"Low motion for 3s or more. Action and markers keep 1s of normal speed on both sides.",false);
    for (i,label) in ["1.5×","2×","4×"].iter().enumerate(){
        c.button(258+106*i as i32,450,96,label,RATE.load(SeqCst)==i as u32,216+i as i32);
    }
    c.text(585,458,202,14,DIM,"Audio follows speed",false);
    c.button(800,450,202,if busy(){"Edit queued"}else{"Choose video"},true,219);
    c.rect(238,517,786,76,0x123337,18);
    c.text(258,525,740,15,MINT,&format!("Trim size savings   •   {}",size(delta)),true);
    c.text(258,555,750,14,FG,"Lifetime savings include the largest verified reduction per source. Originals stay on disk.",false);

}
pub fn execute(j: Job) {
    let result = if j.auto && !review::auto_enabled(&j.path) {
        Ok(None)
    } else {
        render(&j)
    };
    if let Ok(Some((before,after)))=&result {
        if j.speed.is_none() && before>after {
            let mut s=state().lock().unwrap();
            credit(&mut s.d,&j.identity,&j.path,*before,*after);
            save(&mut s);
        }
    }
    STOP.store(false, SeqCst);
    stage("");
    studio::TASK.store(false, SeqCst);
    if !j.auto {
        MANUAL.store(false, SeqCst);
        if !EXIT.load(SeqCst) {
            let note = match result {
                Ok(Some((before,after))) => format!("Edited copy saved to {}\n\n{} → {}. Original kept.", j.dest,size(before),size(after)),
                Ok(None)=>"Trim cancelled".into(),
                Err(e) => format!("Edit stopped. {e}"),
            };
            thread::spawn(move || unsafe {
                msg(null_mut(), &note, false);
            });
        }
    } else if let Err(e) = result {
        state().lock().unwrap().error = format!("Auto trim skipped. {e}");
    }
}
fn render(j: &Job) -> R<Option<(u64,u64)>> {
    let path = &j.path;
    let output = Path::new(&j.dest);
    if output.try_exists()? || key(path)? != j.identity {
        return Err("Source changed or destination exists".into());
    }
    stage("Preparing video edit");
    let source = probe(path, false)?;
    let length = duration(&source)?;
    video(&source)?;
    if !length.is_finite()
        || length<=0. || (j.speed.is_none() && (j.start < 0
        || j.end - j.start < 500
        || j.end as f64 > length * 1000. + 300.))
    {
        return Err("Invalid trim range".into());
    }
    let audio = |m: &Value| {
        m["streams"].as_array().map_or(0, |s| {
            s.iter().filter(|v| v["codec_type"] == "audio").count()
        })
    };
    let dir = output.with_file_name(format!(".bitwise-trim-{}-{}", std::process::id(), now()));
    fs::create_dir(&dir)?;
    let tmp = dir.join("trim.mp4");
    let result = (|| -> R<Option<(u64,u64)>> {
        let out = tmp.to_str().ok_or("Invalid output path")?;
        let seconds=if let Some(rate)=j.speed {
            speed::export(path,out,length,audio(&source),rate,video(&source)?)?
        } else {
        let start = j.start as f64 / 1000.;
        let seconds = (j.end - j.start) as f64 / 1000.;
        run(
            0,
            &[
                "-xerror",
                "-threads",
                "2",
                "-ss",
                &start.to_string(),
                "-i",
                path,
                "-t",
                &seconds.to_string(),
                "-map",
                "0:v:0",
                "-map",
                "0:a?",
                "-c:v",
                "libx264",
                "-crf",
                "18",
                "-preset",
                "veryfast",
                "-threads",
                "3",
                "-c:a",
                "aac",
                "-b:a",
                "192k",
                "-movflags",
                "+faststart",
                out,
            ],
        )?;
        seconds
        };
        stage("Verifying edited copy");
        let meta = probe(out, true)?;
        let len = duration(&meta)?;
        if !len.is_finite()
            || (len - seconds).abs() > 0.3
            || video(&meta)?["codec_name"] != "h264"
            || audio(&meta) != audio(&source)
            || key(path)? != j.identity
        {
            return Err("Video edit verification failed".into());
        }
        wait()?;
        if j.auto && !review::auto_enabled(path) {
            return Ok(None);
        }
        let lengths=(fs::metadata(path)?.len(),fs::metadata(out)?.len());
        move_new(out, output)?;
        Ok(Some(lengths))
    })();
    let _ = fs::remove_file(tmp);
    let _ = fs::remove_dir(dir);
    result
}
#[test]
fn action_window() -> R<()> {
    let mut motion=vec![0;120];
    motion[36..48].fill(1);
    assert_eq!(speed::quiet(&motion,&[(14000,"Kill".into())],20.),vec![(0.,29./6.),(9.,13.),(91./6.,20.)]);
    let mut frames = vec![0.; 179];
    frames[..30].fill(12.);
    let burst = bounds(&frames, false);
    assert_eq!(suggest(burst, &[], 60000), Some([0, 13333]));
    assert_eq!(suggest(burst, &[(110, "Kill".into())], 60000), None);
    assert_eq!(bounds(&frames, true), None);
    assert_eq!(bounds(&[0.; 120], false), None);
    if let Ok(path) = std::env::var("BITWISE_TRIM_FIXTURE") {
        STATE.get_or_init(Default::default);
        let j = Job {
            identity: key(&path)?,
            dest: format!("{path}.test.mp4"),
            path:path.clone(),
            start: 1200,
            end: 4700,
            auto: false,
            speed:None,
        };
        render(&j)?;
        if std::env::var_os("BITWISE_SPEED_TEST").is_some(){
            for rate in [1.5,2.,4.] {
                let fast=Job{speed:Some(rate),dest:format!("{path}.{rate}.mp4"),path:path.clone(),identity:key(&path)?,auto:false,start:0,end:0};
                render(&fast)?;
            }
        }
        assert!(render(&j).is_err());
        assert_eq!(key(&j.path)?, j.identity);
    }
    Ok(())
}
