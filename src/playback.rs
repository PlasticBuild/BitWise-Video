//! Route video opens to the same embedded libVLC child as Library playback.
use super::*;
use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;

const OPEN_FILE: usize = 0x42575631;
pub const SHOW_FILE: u32 = WM_APP + 43;
thread_local! {static PENDING:std::cell::RefCell<Option<String>>=const{std::cell::RefCell::new(None)};}

fn video_path(path: &str) -> bool {
    let p = Path::new(path);
    p.is_absolute()
        && matches!(p.components().next(),Some(std::path::Component::Prefix(v)) if matches!(v.kind(),std::path::Prefix::Disk(_)))
        && !path.contains('\0')
        && !path[2..].contains(':')
        && p.extension().and_then(|x| x.to_str()).is_some_and(|ext| {
            [
                "mp4", "mkv", "avi", "webm", "mov", "m4v", "mts", "m2ts", "ts", "wmv", "mpg",
                "mpeg", "flv", "ogv", "3gp",
            ]
            .contains(&ext.to_ascii_lowercase().as_str())
        })
}
pub fn argument() -> Option<String> {
    let mut args = std::env::args_os().skip(1);
    let path = args.next()?.into_string().ok()?;
    (args.next().is_none() && video_path(&path)).then_some(path)
}
pub unsafe fn forward(other: HWND, path: &str) {
    let packet = COPYDATASTRUCT {
        dwData: OPEN_FILE,
        cbData: path.len() as u32,
        lpData: path.as_ptr() as _,
    };
    let mut result = 0;
    SendMessageTimeoutW(
        other,
        WM_COPYDATA,
        0,
        &packet as *const _ as isize,
        SMTO_ABORTIFHUNG,
        3000,
        &mut result,
    );
}
pub unsafe fn receive(h: HWND, ptr: isize) -> isize {
    let Some(data) = (ptr as *const COPYDATASTRUCT).as_ref() else {
        return 0;
    };
    if data.dwData != OPEN_FILE || data.lpData.is_null() || !(1..=131072).contains(&data.cbData) {
        return 0;
    }
    let Ok(path) = std::str::from_utf8(std::slice::from_raw_parts(
        data.lpData as *const u8,
        data.cbData as usize,
    )) else {
        return 0;
    };
    if !video_path(path) {
        return 0;
    }
    PENDING.with(|p| p.replace(Some(path.to_owned())));
    PostMessageW(h, SHOW_FILE, 0, 0) as isize
}
pub unsafe fn pending(h: HWND) {
    let path = PENDING.with(|p| p.take());
    if let Some(path) = path {
        show(h, &path)
    }
}
pub unsafe fn dropped(h: HWND, drop: HDROP) {
    let n = DragQueryFileW(drop, u32::MAX, null_mut(), 0);
    let len = DragQueryFileW(drop, 0, null_mut(), 0);
    let mut path = vec![0u16; len as usize + 1];
    DragQueryFileW(drop, 0, path.as_mut_ptr(), len + 1);
    DragFinish(drop);
    if n != 1 {
        msg(h, "Drop one video at a time for playback.", false);
        return;
    }
    show(h, &str16(&path))
}
pub unsafe fn show(h: HWND, path: &str) {
    if let Err(e) = play(h, path) {
        msg(h, &e.to_string(), false);
    }
}
pub unsafe fn play(h: HWND, path: &str) -> R<()> {
    play_from(h, path, 0)
}
pub unsafe fn play_from(h: HWND, path: &str, start: usize) -> R<()> {
    if !video_path(path) {
        return Err("Choose a local video file such as MP4, MKV or MOV.".into());
    }
    if update::visible() {
        return Err("Dismiss the update prompt before playing a video.".into());
    }
    if !EDIT.is_null() {
        apply(h, false)
    }
    cancel_hover(h);
    live::clear_hover(h);
    stop_transition(h);
    library::open(h, path, cfg!(test), start)?;
    if PAGE == 7 {
        studio::unload()
    }
    PAGE = 10;
    SetTimer(h, 1, 300, None);
    InvalidateRect(h, null(), 0);
    Ok(())
}
#[cfg(test)]
unsafe extern "system" fn test_host(h: HWND, m: u32, a: usize, b: isize) -> isize {
    if matches!(m, WM_COPYDATA | SHOW_FILE | WM_KEYDOWN | WM_XBUTTONUP) {
        return wnd(h, m, a, b);
    }
    DefWindowProcW(h, m, a, b)
}

#[test]
#[ignore = "requires the local VLC 3 runtime and BITWISE_TEST_CLIP"]
fn open_in_running_window() {
    unsafe {
        let clip = std::env::var("BITWISE_TEST_CLIP").unwrap();
        STATE.set(Default::default()).ok().unwrap();
        let class = w("BitWisePlaybackTestHost");
        let inst = GetModuleHandleW(null());
        let wc = WNDCLASSW {
            lpfnWndProc: Some(test_host),
            hInstance: inst,
            lpszClassName: class.as_ptr(),
            ..zeroed()
        };
        assert_ne!(RegisterClassW(&wc), 0);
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
            inst,
            null(),
        );
        assert!(!h.is_null());
        forward(h, &clip);
        let mut message = zeroed();
        assert_ne!(
            PeekMessageW(&mut message, h, SHOW_FILE, SHOW_FILE, PM_REMOVE),
            0
        );
        DispatchMessageW(&message);
        assert!(PAGE == 10 && library::PLAYING.load(SeqCst));
        assert!(!GetWindow(h, GW_CHILD).is_null());
        SendMessageW(h,WM_XBUTTONUP,(XBUTTON1 as usize)<<16,0);
        assert!(!library::PLAYING.load(SeqCst));
        review::MODE.store(2,SeqCst);
        live::TOP=155;
        let loc=Location::current();
        click(h,1).unwrap();
        loc.remember();
        SendMessageW(h,WM_XBUTTONUP,(XBUTTON1 as usize)<<16,0);
        assert!(PAGE==10 && live::TOP==155 && review::MODE.load(SeqCst)==2);
        assert!(state().lock().unwrap().d.jobs.is_empty());
        DestroyWindow(h);
        UnregisterClassW(class.as_ptr(), inst);
    }
}

#[test]
fn accepts_video_files_only() {
    for path in [
        r"C:\Games\clip.MP4",
        r"D:\Videos\one.bitwise.mp4",
        r"C:\Videos\été.mkv",
    ] {
        assert!(video_path(path));
    }
    for path in [
        "--updated",
        "https://example.com/file.mp4",
        r"\\server\file.mp4",
        r"C:\a.exe",
        r"C:\a.txt:alt.mp4",
        r"C:\list.m3u",
        "file.mp4",
    ] {
        assert!(!video_path(path));
    }
}
