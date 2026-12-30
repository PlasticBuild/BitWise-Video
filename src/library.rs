use super::*;
use std::ffi::{c_char, CString};
type Ptr = *mut std::ffi::c_void;
pub const CLICK_TIMER: usize = 14;
pub fn skip(pos: i64, len: i64, right: bool, markers: &[i64]) -> i64 {
    if right {
        markers
            .iter()
            .copied()
            .find(|&t| t > pos)
            .unwrap_or(len)
            .min(pos + 5000)
            .min(len)
    } else {
        markers
            .iter()
            .copied()
            .rev()
            .find(|&t| t < pos)
            .unwrap_or(0)
            .max(pos - 5000)
            .max(0)
    }
}
pub unsafe fn video_click(h: HWND, b: isize) -> bool {
    let x = b as i16 as i32;
    let y = (b >> 16) as i16 as i32;
    PLAYER.with(|p| {
        let mut borrow = p.borrow_mut();
        let Some(a) = borrow.as_mut() else {
            return false;
        };
        let mut point = POINT { x, y };
        ClientToScreen(h, &mut point);
        let mut r: RECT = zeroed();
        if GetWindowRect(a.child, &mut r) == 0
            || point.x < r.left
            || point.x >= r.right
            || point.y < r.top
            || point.y >= r.bottom
        {
            return false;
        }
        let right = point.x >= (r.left + r.right) / 2;
        if a.tap.take().is_some_and(|(px, py, side)| {
            (px - x).abs() <= GetSystemMetrics(SM_CXDOUBLECLK)
                && (py - y).abs() <= GetSystemMetrics(SM_CYDOUBLECLK)
                && side == right
        }) {
            KillTimer(h, CLICK_TIMER);
            let len = (a.api.media_player_get_length)(a.mp);
            let pos = (a.api.media_player_get_time)(a.mp);
            if pos >= 0 && len > 0 {
                let target = skip(pos, len, right, &review::markers(&a.path));
                (a.api.media_player_set_time)(a.mp, target);
            }
        } else {
            a.tap = Some((x, y, right));
            SetTimer(h, CLICK_TIMER, GetDoubleClickTime(), None);
        }
        true
    })
}
pub unsafe fn single(h: HWND) {
    KillTimer(h, CLICK_TIMER);
    if PLAYER
        .with(|p| p.borrow_mut().as_mut().and_then(|a| a.tap.take()))
        .is_some()
    {
        control(131, 0);
    }
}
pub static PLAYING: AtomicBool = AtomicBool::new(false);
// Resolve the VLC 3 desktop runtime only when a clip is opened.
macro_rules! api {
    ($($name:ident: $ty:ty),+ $(,)?)=>{
        struct Api { $($name:$ty,)+ }
        impl Api{
            unsafe fn load()->R<Self>{
                let path=media_path(1).map(|p|p.join("libvlc.dll")).filter(|p|p.is_file()).unwrap_or_else(||PathBuf::from(r"C:\Program Files\VideoLAN\VLC\libvlc.dll"));
                let dll=LoadLibraryExW(w(&path.to_string_lossy()).as_ptr(),null_mut(),LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR|LOAD_LIBRARY_SEARCH_SYSTEM32);
                if dll.is_null(){return Err("Run BitWise Video Setup to install the missing VLC player.".into())}
                Ok(Self{$($name:std::mem::transmute::<unsafe extern "system" fn()->isize,$ty>(GetProcAddress(dll,concat!("libvlc_",stringify!($name),"\0").as_ptr()).ok_or("VLC 3 playback functions unavailable")?),)+})
            }
        }
    }
}
api! {
    new:unsafe extern "C" fn(i32,*const *const c_char)->Ptr,
    release:unsafe extern "C" fn(Ptr),
    media_new_path:unsafe extern "C" fn(Ptr,*const c_char)->Ptr,
    media_add_option:unsafe extern "C" fn(Ptr,*const c_char),
    media_release:unsafe extern "C" fn(Ptr),
    media_player_new_from_media:unsafe extern "C" fn(Ptr)->Ptr,
    media_player_release:unsafe extern "C" fn(Ptr),
    media_player_set_hwnd:unsafe extern "C" fn(Ptr,HWND),
    media_player_play:unsafe extern "C" fn(Ptr)->i32,
    media_player_stop:unsafe extern "C" fn(Ptr),
    media_player_set_pause:unsafe extern "C" fn(Ptr,i32),
    media_player_get_state:unsafe extern "C" fn(Ptr)->i32,
    media_player_get_time:unsafe extern "C" fn(Ptr)->i64,
    media_player_set_time:unsafe extern "C" fn(Ptr,i64),
    media_player_get_length:unsafe extern "C" fn(Ptr)->i64,
    audio_set_mute:unsafe extern "C" fn(Ptr,i32),
    video_get_size:unsafe extern "C" fn(Ptr,u32,*mut u32,*mut u32)->i32,
}
struct Player {
    api: &'static Api,
    instance: Ptr,
    mp: Ptr,
    child: HWND,
    tap: Option<(i32, i32, bool)>,
    trim:Option<[i64;2]>,
    preview_end:std::cell::Cell<i64>,
    title: String,
    path: String,
    muted: bool,
}
thread_local! {static PLAYER:std::cell::RefCell<Option<Player>>=const{std::cell::RefCell::new(None)};}
pub fn included(j: &Job) -> bool {
    j.bin.is_none() && j.action == "Convert"
        && matches!(j.status.as_str(), "Replaced" | "Saved")
        && !j.output.is_empty()
}
pub unsafe fn resize(h: HWND) {
    let child = PLAYER.with(|p| p.borrow().as_ref().map(|a| a.child));
    if let Some(child) = child {
        let v = View::window(h);
        let inset = if PEEK.load(SeqCst) && v.side == 58 {
            94
        } else {
            0
        };
        MoveWindow(
            child,
            v.x + (263 + inset) * v.w / 1060,
            v.y + 101 * v.h / 690,
            (736 + v.extra - inset) * v.w / 1060,
            (414 + v.tall) * v.h / 690,
            1,
        );
    }
}
pub fn preview_until(seconds:f64){PLAYER.with(|p|if let Some(a)=p.borrow().as_ref(){a.preview_end.set((seconds*1000.) as i64)})}
pub unsafe fn close() {
    seek::close();
    let old = PLAYER.with(|p| p.borrow_mut().take());
    if let Some(a) = old {
        (a.api.media_player_stop)(a.mp);
        (a.api.media_player_release)(a.mp);
        (a.api.release)(a.instance);
        KillTimer(GetParent(a.child), CLICK_TIMER);
        KillTimer(GetParent(a.child), seek::TIMER);
        DestroyWindow(a.child);
        PLAYING.store(false, SeqCst);
    }
}
pub unsafe fn open(h: HWND, path: &str, muted: bool, start: usize) -> R<()> {
    if !Path::new(path).is_file() {
        return Err("This video has been moved or removed.".into());
    }
    let filename = CString::new(path)?;
    static API: OnceLock<Api> = OnceLock::new();
    if API.get().is_none() {
        let _ = API.set(Api::load()?);
    }
    let api = API.get().unwrap();
    close();
    let args = [
        c"--no-video-title-show".as_ptr(),
        c"--no-spu".as_ptr(),
        c"--no-media-library".as_ptr(),
        c"--quiet".as_ptr(),
    ];
    let instance = (api.new)(args.len() as _, args.as_ptr());
    if instance.is_null() {
        return Err("Unable to initialize VLC.".into());
    }
    let media = (api.media_new_path)(instance, filename.as_ptr());
    if media.is_null() {
        (api.release)(instance);
        return Err("Could not load this clip.".into());
    }
    if start > 0 {
        let option = CString::new(format!(":start-time={start}")).unwrap();
        (api.media_add_option)(media, option.as_ptr());
    }
    let mp = (api.media_player_new_from_media)(media);
    (api.media_release)(media);
    if mp.is_null() {
        (api.release)(instance);
        return Err("No player available.".into());
    }
    let child = CreateWindowExW(
        0,
        w("STATIC").as_ptr(),
        null(),
        WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN | 0x04,
        0,
        0,
        1,
        1,
        h,
        null_mut(),
        null_mut(),
        null(),
    );
    if child.is_null() {
        (api.media_player_release)(mp);
        (api.release)(instance);
        return Err("Video window unavailable".into());
    }
    EnableWindow(child, 0);
    (api.media_player_set_hwnd)(mp, child);
    PLAYER.with(|p| {
        *p.borrow_mut() = Some(Player {
            api,
            instance,
            mp,
            child,
            tap: None,
            trim:None,
            preview_end:std::cell::Cell::new(0),
            title: name(path),
            path: path.into(),
            muted,
        })
    });
    PLAYING.store(true, SeqCst);
    SetTimer(h,seek::TIMER,100,None);
    resize(h);
    if muted {
        (api.audio_set_mute)(mp, 1);
    }
    if (api.media_player_play)(mp) < 0 {
        close();
        return Err("Playback failed".into());
    }
    Ok(())
}
pub unsafe fn control(id: i32, x: i32) {
    if id == 130 {
        close();
        return;
    }
    PLAYER.with(|p| {
        let mut borrow = p.borrow_mut();
        let Some(a) = borrow.as_mut() else { return };
        let api = a.api;
        let mp = a.mp;
        match id {
            131 => match (api.media_player_get_state)(mp) {
                6 | 7 => {
                    (api.media_player_stop)(mp);
                    (api.media_player_play)(mp);
                }
                4 => (api.media_player_set_pause)(mp, 0),
                _ => (api.media_player_set_pause)(mp, 1),
            },
            132 => {
                a.muted = !a.muted;
                (api.audio_set_mute)(mp, a.muted as i32);
            }
            133 => {
                a.preview_end.set(0);
                let len = (api.media_player_get_length)(mp);
                if len > 0 {
                    (api.media_player_set_time)(
                        mp,
                        seek::target(x-263,len,TRACK,&review::events(&a.path)).0,
                    );
                }
            }
            _ => (),
        }
    });
}
pub fn trimming()->bool {PLAYER.with(|p|p.borrow().as_ref().is_some_and(|a|a.trim.is_some()))}
pub unsafe fn trim_control(h:HWND,id:i32)->R<()> {
    let mut export=None;
    PLAYER.with(|p|->R<()>{
        let mut player=p.borrow_mut();
        let a=player.as_mut().ok_or("Open a video first.")?;
        let len=(a.api.media_player_get_length)(a.mp);
        if len<500 {return Err("Wait for a video of at least half a second to load.".into())}
        let current=if (a.api.media_player_get_state)(a.mp)==6 {len}else{(a.api.media_player_get_time)(a.mp).clamp(0,len)};
        a.preview_end.set(0);
        if id==195 {
            if a.trim.is_some(){a.trim=None}else{
                (a.api.media_player_set_pause)(a.mp,1);
                a.trim=Some([0,len]);
            }
            return Ok(())
        }
        let range=a.trim.as_mut().ok_or("Choose Trim first.")?;
        match id {
            196 if current+500<=range[1]=>range[0]=current,
            197 if current>=range[0]+500=>range[1]=current,
            198=>{
                let f=review::snapshot().flags(&a.path);
                let identity=key(&a.path)?;
                *range=review::results().lock().unwrap().get(&a.path).filter(|m|m.key==identity)
                    .and_then(|m|m.suggestion(f,len)).ok_or("No clear quiet edge found. Set start and end manually, or review this clip first.")?;
            }
            199=>{
                if (a.api.media_player_get_state)(a.mp)==6 {(a.api.media_player_stop)(a.mp);(a.api.media_player_play)(a.mp);}
                (a.api.media_player_set_time)(a.mp,range[0]);
                a.preview_end.set(range[1]);
                (a.api.media_player_set_pause)(a.mp,0);
            }
            200=>export=Some((a.path.clone(),*range)),
            _=>return Err("Start must be at least half a second before the end.".into())
        }
        Ok(())
    })?;
    if let Some((path,range))=export{trim::manual(h,path,range)?}
    Ok(())
}
pub unsafe fn export_current(h: HWND) -> R<()> {
    let path = PLAYER
        .with(|p| p.borrow().as_ref().map(|a| a.path.clone()))
        .ok_or("Open a video first")?;
    export::start(h, path)
}
pub unsafe fn seek_hover(h:HWND,v:View,x:i32,y:i32){
    let width=736+v.extra;
    if !(263..263+width).contains(&x) || !(515+v.tall..541+v.tall).contains(&y) || update::visible(){
        seek::hide();
        return
    }
    PLAYER.with(|p|{
        let borrow=p.borrow();
        if let Some(a)=borrow.as_ref(){
            let len=(a.api.media_player_get_length)(a.mp);
            if len>0 {
                let (ms,label)=seek::target(x-263,len,width,&review::events(&a.path));
                seek::show(h,v,x,&a.path,ms,label);
            }
        }
    });
}
pub fn begin_trim(){
    PLAYER.with(|p|if let Some(a)=p.borrow_mut().as_mut(){a.trim=Some([0,i64::MAX]);});
}
static mut TRACK: i32 = 736;
pub unsafe fn draw(c: &Canvas, v: View) {
    let (dx, dy) = (v.extra, v.tall);
    TRACK = 736 + dx;
    PLAYER.with(|p| {
        let mut borrow = p.borrow_mut();
        let Some(a) = borrow.as_mut() else { return };
        let state = (a.api.media_player_get_state)(a.mp);
        if a.trim==Some([0,i64::MAX]) {
            let len=(a.api.media_player_get_length)(a.mp);
            if len>0 && state==3 {
                a.trim=Some([0,len]);
                (a.api.media_player_set_pause)(a.mp,1);
                (a.api.media_player_set_time)(a.mp,0);
            }
        }
        let (mut width, mut height) = (0, 0);
        if let Some(label)=seek::caption(){
            c.text(637+dx,31,205,14,0xffc164,&label,true);
        } else if (a.api.video_get_size)(a.mp, 0, &mut width, &mut height) == 0 {
            c.text(650+dx, 31, 180, 14, DIM, &format!("{width} × {height}"), true);
        }
        let total = (a.api.media_player_get_length)(a.mp).max(1);

        let elapsed = if state == 6 {
            total
        } else {
            (a.api.media_player_get_time)(a.mp).clamp(0, total)
        };
        if a.preview_end.get()>0 && elapsed>=a.preview_end.get() && state==3{
            a.preview_end.set(0);
            (a.api.media_player_set_pause)(a.mp,1);
        }
        let stamp = |v: i64| format!("{:02}:{:02}", v / 60000, v / 1000 % 60);
        c.button(847 + dx, 24, 176, if montage::OPEN.load(SeqCst){"‹   Montage"}else{"‹   Back to library"}, false, 130);
        c.button(512+dx,24,116,if a.trim.is_some(){"Done"}else{"Trim"},a.trim.is_some(),195);
        if let Some([start,end])=a.trim.filter(|r|r[1]!=i64::MAX) {
            let clock=|ms|format!("{}.{:01}",stamp(ms),ms/100%10);
            c.button(238,62,148,&format!("In   {}",clock(start)),false,196);
            c.button(393,62,148,&format!("Out   {}",clock(end)),false,197);
            c.button(549,62,123,"Suggest",false,198);
            c.button(680,62,126,"Preview",false,199);
            c.button(814,62,185,if trim::busy(){"Trim queued"}else{"Save trimmed copy"},true,200);
        }
        c.rect(263, 525 + dy, TRACK, 6, LINE, 5);
        c.rect(
            263,
            525 + dy,
            (elapsed * TRACK as i64 / total) as i32,
            6,
            MINT,
            5,
        );
        if total>1 {
            if let Some([lo,hi])=a.trim {
                let pos=|t:i64|263+seek::position(t,total,TRACK);
                c.rect(pos(lo),534+dy,pos(hi)-pos(lo),3,MINT,3);
                for t in [lo,hi]{c.rect(pos(t)-2,517+dy,5,22,MINT,3);}
            }
        }
        if total > 1 {
            for t in review::markers(&a.path).into_iter().filter(|&t| t < total) {
                let x = 263 + (t * TRACK as i64 / total) as i32;
                c.rect(x - 3, 520 + dy, 7, 16, 0x101826, 3);
                c.rect(x - 2, 521 + dy, 5, 14, 0xffc164, 3);
            }
        }
        hit(263, 515 + dy, TRACK, 26, 133);
        c.button(
            263,
            548 + dy,
            96,
            match state {
                4 => "Play",
                6 | 7 => "Replay",
                _ => "Pause",
            },
            true,
            131,
        );
        c.button(
            368,
            548 + dy,
            97,
            if a.muted { "Unmute" } else { "Mute" },
            false,
            132,
        );
        c.button(
            475,
            548 + dy,
            113,
            if export::busy() {
                "Saving…"
            } else {
                "Export"
            },
            false,
            153,
        );
        c.text(
            600,
            555 + dy,
            133,
            14,
            MINT,
            &format!("{} / {}", stamp(elapsed), stamp(total)),
            true,
        );
        c.text(
            738,
            555 + dy,
            267 + dx,
            14,
            FG,
            if a.trim.is_some() {"Seek, then click In or Out"} else if state == 7 {
                "Playback failed"
            } else {
                &a.title
            },
            true,
        );
    });
}
#[test]
fn library_filters() {
    let mut j = Job {
        action: "Convert".into(),
        status: "Replaced".into(),
        output: "clip.mp4".into(),
        ..Default::default()
    };
    assert!(included(&j));
    j.status = "Saved".into();
    assert!(included(&j));
    j.action = "Audio".into();
    assert!(!included(&j));
    j.action = "Convert".into();
    j.status = "Running".into();
    assert!(!included(&j));
}
#[cfg(test)]
#[test]
#[ignore = "Needs a local clip and VLC 3"]
fn playback_smoke() {
    unsafe {
        let path = std::env::var("BITWISE_TEST_CLIP").unwrap();
        unsafe extern "system" fn test_proc(h:HWND,m:u32,a:usize,b:isize)->isize {
            match m {
                WM_MOUSEMOVE => {
                    let v=View::window(h);
                    let (x,y)=v.local(b as i16 as i32,(b>>16) as i16 as i32);
                    seek_hover(h,v,x,y);
                    0
                }
                seek::READY => wnd(h,m,a,b),
                _ => DefWindowProcW(h,m,a,b)
            }
        }
        let class=w("BitWisePlaybackTest");
        let mut wc:WNDCLASSW=zeroed();
        wc.lpfnWndProc=Some(test_proc);
        wc.hInstance=GetModuleHandleW(null());
        wc.lpszClassName=class.as_ptr();
        assert_ne!(RegisterClassW(&wc),0);
        let h = CreateWindowExW(
            0,
            class.as_ptr(),
            null(),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            0,
            0,
            1080,
            730,
            null_mut(),
            null_mut(),
            null_mut(),
            null(),
        );
        assert!(!h.is_null());
        open(h, &path, true, 2).unwrap();
        let pump = |ms: u64| {
            let start = Instant::now();
            while start.elapsed().as_millis() < ms as u128 {
                let mut m = zeroed();
                while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
                thread::sleep(Duration::from_millis(12));
            }
        };
        pump(2500);
        PLAYER.with(|p| {
            let b = p.borrow();
            let a = b.as_ref().unwrap();
            let (mut width, mut height) = (0, 0);
            assert_eq!(GetParent(a.child), h);
            let time = (a.api.media_player_get_time)(a.mp);
            (a.api.video_get_size)(a.mp, 0, &mut width, &mut height);
            println!("Decoded {width} x {height} at {time}ms");
            assert!(width > 0 && height > 0 && time > 2500);
        });
        control(131, 0);
        pump(300);
        PLAYER.with(|p| {
            let b = p.borrow();
            let a = b.as_ref().unwrap();
            assert_eq!((a.api.media_player_get_state)(a.mp), 4);
        });
        ShowWindow(h,SW_SHOWNOACTIVATE);
        let v=View::window(h);
        let y=v.y+(528+v.tall)*v.h/690;
        SendMessageW(h,WM_MOUSEMOVE,0,((y<<16)|500) as isize);
        pump(1300);
        seek::check_preview(h);
        ShowWindow(h,SW_HIDE);
        export::test_playing_copy(&path);
        control(133, 631);
        control(131, 0);
        pump(1000);
        PLAYER.with(|p| {
            let b = p.borrow();
            let a = b.as_ref().unwrap();
            assert!(
                (a.api.media_player_get_time)(a.mp) > (a.api.media_player_get_length)(a.mp) / 3
            );
        });
        close();
        DestroyWindow(h);
        assert!(!PLAYING.load(SeqCst));
    }
}

thread_local! {
    static FOLDER:std::cell::RefCell<Option<String>>=const{std::cell::RefCell::new(None)};
    static DIRS:std::cell::RefCell<Vec<String>>=const{std::cell::RefCell::new(Vec::new())};
}
fn parent(j: &Job) -> String {
    Path::new(&j.output)
        .parent()
        .unwrap_or(Path::new(""))
        .to_string_lossy()
        .into_owned()
}
pub fn selected(j: &Job) -> bool {
    FOLDER.with(|f| {
        f.borrow()
            .as_ref()
            .is_some_and(|s| s.eq_ignore_ascii_case(&parent(j)))
    })
}
pub fn restore(path: Option<String>) {
    FOLDER.with(|f| *f.borrow_mut() = path);
}
pub fn folder_path() -> Option<String> {
    FOLDER.with(|f| f.borrow().clone())
}
pub fn folder_name() -> String {
    FOLDER.with(|f| f.borrow().as_ref().map_or(String::new(), |s| name(s)))
}
pub unsafe fn select(index: Option<usize>) {
    let path = index.and_then(|i| DIRS.with(|d| d.borrow().get(i).cloned()));
    FOLDER.with(|f| *f.borrow_mut() = path);
    live::TOP = 0;
}
fn hevc(j: &Job) -> bool {
    matches!(j.codec.as_str(), "H.265" | "NVENC" | "HEVC") || j.codec.starts_with("HEVC ")
}
fn incompatible(j: &Job, target: usize) -> bool {
    included(j)
        && match target {
            1 => hevc(j),
            2 => j.codec == "AV1" || j.codec.starts_with("AV1 "),
            _ => false,
        }
}
pub unsafe fn folders(c: &Canvas, d: &Data, v: View) -> bool {
    if FOLDER.with(|f| f.borrow().is_some()) {
        return false;
    }
    let mut groups = std::collections::BTreeMap::new();
    for j in d.jobs.iter().filter(|j| included(j)) {
        let p = parent(j);
        let row = groups
            .entry(p.to_lowercase())
            .or_insert((p, 0usize, 0u64, 0, 0));
        row.1 += 1;
        row.2 += j.after;
        if j.codec == "AV1" || j.codec.starts_with("AV1 ") {
            row.3 += 1
        } else if hevc(j) {
            row.4 += 1
        }
    }
    let n = groups.len();
    DIRS.with(|list| *list.borrow_mut() = groups.values().map(|g| g.0.clone()).collect());
    let total: usize = groups.values().map(|g| g.1).sum();
    c.text(
        238,
        102,
        300 + v.extra,
        18,
        MINT,
        &format!("Folders   /   {n}      •      {total} videos"),
        true,
    );
    c.button(548 + v.extra, 101, 138, "7-day bin", false, 157);
    c.button(697 + v.extra, 101, 175, "Clip Review", true, 154);
    c.button(885 + v.extra, 101, 140, "Watch folders", false, 3);
    if n == 0 {
        c.text(
            238,
            177,
            720,
            17,
            DIM,
            "Open a video above or drop one here. Converted videos appear here by folder.",
            false,
        );
    }
    let cols = ((786 + v.extra) / 395).max(1);
    let stride = (786 + v.extra) / cols;
    let rows = (n as i32 + cols - 1) / cols;
    let span = live::SPAN;
    live::MAX = (rows * 128 - span).max(0);
    live::TOP = live::TOP.clamp(0, live::MAX);
    let saved = SaveDC(c.dc);
    IntersectClipRect(c.dc, 230, 154, 1010 + v.extra, 154 + span);
    for (i, (path, count, bytes, av1, h265)) in groups.into_values().enumerate() {
        let x = 238 + i as i32 % cols * stride;
        let y = 157 + i as i32 / cols * 128 - live::TOP;
        let width = stride - 14;
        if y + 114 < 154 || y >= 154 + span {
            continue;
        }
        c.rect(x, y, width, 114, PANEL, 18);
        c.rect(x + 18, y + 21, 22, 14, 0x39c9b3, 6);
        c.rect(x + 18, y + 27, 45, 28, MINT, 7);
        let title = name(&path);
        c.text(
            x + 78,
            y + 12,
            width - 112,
            18,
            FG,
            if title.is_empty() { &path } else { &title },
            true,
        );
        c.text(x + 78, y + 40, width - 101, 13, DIM, &path, false);
        c.text(x + width - 32, y + 21, 20, 23, MINT, "›", true);
        c.text(
            x + 18,
            y + 76,
            width - 31,
            14,
            MINT,
            &format!(
                "{count} videos   •   {}   •   {av1} AV1   /   {h265} H.265",
                size(bytes)
            ),
            true,
        );
        let t = y.max(154);
        hit(
            x,
            t,
            width,
            (y + 114).min(154 + span) - t,
            2_000_000 + i as i32,
        );
    }
    RestoreDC(c.dc, saved);
    if live::MAX > 0 {
        live::THUMB = (span * span / (span + live::MAX)).max(30);
        let y = 154 + live::TOP * (span - live::THUMB) / live::MAX;
        c.rect(1016 + v.extra, 154, 6, span, LINE, 6);
        c.rect(1015 + v.extra, y, 8, live::THUMB, DIM, 8);
        hit(1007 + v.extra, 154, 25, span, 119);
    }
    true
}
pub unsafe fn recompress(h: HWND) -> R<()> {
    let jobs: Vec<Job> = state()
        .lock()
        .unwrap()
        .d
        .jobs
        .iter()
        .filter(|j| included(j) && selected(j))
        .cloned()
        .collect();
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return Err("Cannot open format menu".into());
    }
    for i in 1..=2 {
        let n = jobs.iter().filter(|j| incompatible(j, i)).count();
        AppendMenuW(
            menu,
            if n == 0 { MF_GRAYED } else { MF_STRING },
            i,
            w(&format!("Convert {n} to {}", CODECS[i])).as_ptr(),
        );
    }
    let mut p = POINT { x: 0, y: 0 };
    GetCursorPos(&mut p);
    let target =
        popup::show(menu, TPM_RETURNCMD | TPM_NONOTIFY, p.x, p.y, 0, h, null()) as usize;
    
    if !(1..=2).contains(&target) {
        return Ok(());
    }
    let sources: Vec<_> = jobs.iter().filter(|j| incompatible(j, target)).collect();
    let mut o = state().lock().unwrap().d.opt.clone();
    o.codec = target;
    o.recycle = false;
    o.retain = 0;
    if !msg(h,&format!("Convert {} videos in {} to {} using {}?\n\nMatching formats are skipped. Existing videos are kept. Re-encoding can reduce quality. Only smaller copies that pass verification are saved.",sources.len(),folder_name(),CODECS[target],PROFILES[o.profile]),true){return Ok(())}
    let list: Vec<_> = sources
        .iter()
        .filter_map(|j| {
            let path = &j.output;
            if fs::metadata(path).ok()?.len() != j.after {
                return None;
            }
            let dest = Path::new(path)
                .with_extension(format!("bitwise.{}.mp4", CODECS[target].replace('.', "")));
            if dest.exists() {
                return None;
            }
            Some((path.clone(), key(path).ok()?))
        })
        .collect();
    let mut s = state().lock().unwrap();
    let mut added = 0;
    for (path, k) in list {
        if s.d
            .jobs
            .iter()
            .any(|j| j.key == k && matches!(&*j.status, "Queued" | "Running"))
        {
            continue;
        }
        s.d.jobs.push(Job {
            path,
            key: k,
            opt: o.clone(),
            action: "Convert".into(),
            status: "Queued".into(),
            recompress: true,
            ..Default::default()
        });
        added += 1;
    }
    save(&mut s);
    let error = s.error.clone();
    drop(s);
    if !error.is_empty() {
        return Err(error.into());
    }
    msg(h,&format!("Queued {added} of {}. Unavailable, changed, already queued or previously exported files are skipped.",sources.len()),false);
    Ok(())
}
#[test]
fn formats_and_folders() {
    let mut j = Job {
        action: "Convert".into(),
        status: "Saved".into(),
        output: r"D:\Clips\run.mp4".into(),
        codec: "NVENC".into(),
        ..Default::default()
    };
    assert!(incompatible(&j, 1) && !incompatible(&j, 2));
    j.codec = "AV1".into();
    assert!(incompatible(&j, 2) && !incompatible(&j, 1));
    FOLDER.with(|f| *f.borrow_mut() = Some(r"D:\Clips".into()));
    assert!(selected(&j));
    j.output = r"D:\Elsewhere\run.mp4".into();
    assert!(!selected(&j));
    FOLDER.with(|f| *f.borrow_mut() = None);
}

#[test]
#[ignore = "Runs an isolated HEVC to AV1 conversion with local media tools"]
fn mixed_library() {
    let root = std::env::temp_dir().join(format!("bitwise-test-{}-{}", std::process::id(), now()));
    fs::create_dir(&root).unwrap();
    std::env::set_var("LOCALAPPDATA", &root);
    fs::create_dir_all(home()).unwrap();
    STATE
        .set(Arc::new(Mutex::new(State::default())))
        .ok()
        .unwrap();
    let path = home()
        .join("test.bitwise.H265.mp4")
        .to_string_lossy()
        .into_owned();
    run(
        0,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=640x360:rate=30",
            "-t",
            "5",
            "-c:v",
            "libx265",
            "-preset",
            "ultrafast",
            "-crf",
            "6",
            &path,
        ],
    )
    .unwrap();
    let digest = hash(&path).unwrap();
    let mut j = Job {
        key: key(&path).unwrap(),
        path: path.clone(),
        status: "Running".into(),
        action: "Convert".into(),
        recompress: true,
        opt: Opt {
            profile: 6,
            codec: 1,
            rate: 900,
            quality: 55,
            hud: 0,
            samples: 1,
            min: 0,
            recycle: false,
            ..Default::default()
        },
        ..Default::default()
    };
    process(&mut j).unwrap();
    assert!(j.after < j.before);
    assert_eq!(hash(&path).unwrap(), digest);
    assert_eq!(
        video(&probe(&j.output, false).unwrap()).unwrap()["codec_name"],
        "av1"
    );
    let mut skip = j.clone();
    skip.path = j.output.clone();
    skip.key = key(&skip.path).unwrap();
    assert!(process(&mut skip)
        .unwrap_err()
        .to_string()
        .contains("Already matching"));
    println!(
        "HEVC {} bytes to AV1 {} bytes, source unchanged, matching AV1 skipped",
        j.before, j.after
    );
    fs::remove_file(j.output).unwrap();
    fs::remove_file(path).unwrap();
    let _ = fs::remove_dir(home());
    let _ = fs::remove_dir(root);
}
