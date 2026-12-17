use super::*;
use std::ffi::{c_char, CString};
type Ptr = *mut std::ffi::c_void;
pub static PLAYING: AtomicBool = AtomicBool::new(false);
// Resolve the VLC 3 desktop runtime only when a clip is opened.
macro_rules! api {
    ($($name:ident: $ty:ty),+ $(,)?)=>{
        struct Api { $($name:$ty,)+ }
        impl Api{
            unsafe fn load()->R<Self>{
                let dll=LoadLibraryExW(w(r"C:\Program Files\VideoLAN\VLC\libvlc.dll").as_ptr(),null_mut(),LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR|LOAD_LIBRARY_SEARCH_SYSTEM32);
                if dll.is_null(){return Err("Install 64-bit VLC 3 in its default location to play videos inside BitWise.".into())}
                Ok(Self{$($name:std::mem::transmute::<unsafe extern "system" fn()->isize,$ty>(GetProcAddress(dll,concat!("libvlc_",stringify!($name),"\0").as_ptr()).ok_or("VLC 3 playback functions unavailable")?),)+})
            }
        }
    }
}
api! {
    new:unsafe extern "C" fn(i32,*const *const c_char)->Ptr,
    release:unsafe extern "C" fn(Ptr),
    media_new_path:unsafe extern "C" fn(Ptr,*const c_char)->Ptr,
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
    title: String,
    muted: bool,
}
thread_local! {static PLAYER:std::cell::RefCell<Option<Player>>=const{std::cell::RefCell::new(None)};}
pub fn included(j: &Job) -> bool {
    j.action == "Convert"
        && matches!(j.status.as_str(), "Replaced" | "Saved")
        && !j.output.is_empty()
}
pub unsafe fn resize(h: HWND) {
    let child = PLAYER.with(|p| p.borrow().as_ref().map(|a| a.child));
    if let Some(child) = child {
        let v = View::window(h);
        MoveWindow(
            child,
            v.x + 263 * v.w / 1060,
            v.y + 101 * v.h / 690,
            736 * v.w / 1060,
            414 * v.h / 690,
            1,
        );
    }
}
pub unsafe fn close() {
    let old = PLAYER.with(|p| p.borrow_mut().take());
    if let Some(a) = old {
        (a.api.media_player_stop)(a.mp);
        (a.api.media_player_release)(a.mp);
        (a.api.release)(a.instance);
        DestroyWindow(a.child);
        PLAYING.store(false, SeqCst);
    }
}
pub unsafe fn open(h: HWND, path: &str, muted: bool) -> R<()> {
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
    (api.media_player_set_hwnd)(mp, child);
    PLAYER.with(|p| {
        *p.borrow_mut() = Some(Player {
            api,
            instance,
            mp,
            child,
            title: name(path),
            muted,
        })
    });
    PLAYING.store(true, SeqCst);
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
                let len = (api.media_player_get_length)(mp);
                if len > 0 {
                    (api.media_player_set_time)(mp, len * (x - 263).clamp(0, 736) as i64 / 736);
                }
            }
            _ => (),
        }
    });
}
pub unsafe fn draw(c: &Canvas) {
    PLAYER.with(|p| {
        let borrow = p.borrow();
        let Some(a) = borrow.as_ref() else { return };
        let state = (a.api.media_player_get_state)(a.mp);
        let (mut width, mut height) = (0, 0);
        if (a.api.video_get_size)(a.mp, 0, &mut width, &mut height) == 0 {
            c.text(650, 31, 180, 14, DIM, &format!("{width} × {height}"), true);
        }
        let total = (a.api.media_player_get_length)(a.mp).max(1);
        let elapsed = if state == 6 {
            total
        } else {
            (a.api.media_player_get_time)(a.mp).clamp(0, total)
        };
        let stamp = |v: i64| format!("{:02}:{:02}", v / 60000, v / 1000 % 60);
        c.button(847, 24, 176, "‹   Back to library", false, 130);
        c.rect(263, 525, 736, 6, LINE, 5);
        c.rect(263, 525, (elapsed * 736 / total) as i32, 6, MINT, 5);
        hit(263, 515, 736, 26, 133);
        c.button(
            263,
            548,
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
            548,
            97,
            if a.muted { "Unmute" } else { "Mute" },
            false,
            132,
        );
        c.text(
            479,
            555,
            133,
            14,
            MINT,
            &format!("{} / {}", stamp(elapsed), stamp(total)),
            true,
        );
        c.text(
            614,
            555,
            391,
            14,
            FG,
            if state == 7 {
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
        let h = CreateWindowExW(
            0,
            w("STATIC").as_ptr(),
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
        open(h, &path, true).unwrap();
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
            let time = (a.api.media_player_get_time)(a.mp);
            (a.api.video_get_size)(a.mp, 0, &mut width, &mut height);
            println!("Decoded {width} x {height} at {time}ms");
            assert!(width > 0 && height > 0 && time > 0);
        });
        control(131, 0);
        pump(300);
        PLAYER.with(|p| {
            let b = p.borrow();
            let a = b.as_ref().unwrap();
            assert_eq!((a.api.media_player_get_state)(a.mp), 4);
        });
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
