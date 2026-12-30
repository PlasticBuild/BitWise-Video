use super::*;
pub const TIMER: usize = 9601;
pub unsafe fn track(h: HWND) {
    let mut pt = POINT { x: 0, y: 0 };
    if GetForegroundWindow() != h
        || GetCursorPos(&mut pt) == 0
        || WindowFromPoint(pt) != h
        || ScreenToClient(h, &mut pt) == 0
    {
        hide();
        return;
    }
    let v = View::window(h);
    let (x, y) = v.local(pt.x, pt.y);
    library::seek_hover(h, v, x, y);
}
unsafe extern "system" fn popup(h: HWND, m: u32, a: usize, b: isize) -> isize {
    match m {
        WM_PAINT => {
            let mut ps = zeroed();
            let dc = BeginPaint(h, &mut ps);
            let mut r = zeroed();
            GetClientRect(h, &mut r);
            let mem = CreateCompatibleDC(dc);
            let bmp = CreateCompatibleBitmap(dc, r.right, r.bottom);
            if !mem.is_null() && !bmp.is_null() {
                let old = SelectObject(mem, bmp);
                draw(mem, r);
                BitBlt(dc, 0, 0, r.right, r.bottom, mem, 0, 0, SRCCOPY);
                SelectObject(mem, old);
            } else {
                draw(dc, r);
            }
            if !bmp.is_null() {
                DeleteObject(bmp);
            }
            if !mem.is_null() {
                DeleteDC(mem);
            }
            EndPaint(h, &ps);
            0
        }
        WM_NCHITTEST => HTTRANSPARENT as isize,
        _ => DefWindowProcW(h, m, a, b),
    }
}
pub const READY: u32 = WM_APP + 52;
const BYTES: usize = 256 * 144 * 3;
static SESSION: AtomicU32 = AtomicU32::new(0);
static TICKET: AtomicU32 = AtomicU32::new(0);
static WORKER: OnceLock<thread::Thread> = OnceLock::new();
static REQUEST: Mutex<Option<(usize, String, i64, u32, u32)>> = Mutex::new(None);
static FRAME: Mutex<Option<(u32, Vec<u8>)>> = Mutex::new(None);
thread_local! {
    static WINDOW:std::cell::Cell<HWND>=const{std::cell::Cell::new(null_mut())};
    static LABEL:std::cell::RefCell<Option<(i64,String)>>=const{std::cell::RefCell::new(None)};
}

pub fn position(time: i64, total: i64, width: i32) -> i32 {
    (time.clamp(0, total) as i128 * width as i128 / total.max(1) as i128) as i32
}
pub fn target(offset: i32, total: i64, width: i32, events: &[(i64, String)]) -> (i64, String) {
    let x = offset.clamp(0, width);
    let exact = (total as i128 * x as i128 / width.max(1) as i128) as i64;
    let nearest = events
        .iter()
        .filter(|(t, _)| *t >= 0 && *t < total)
        .min_by_key(|(t, _)| ((position(*t, total, width) - x).abs(), t.abs_diff(exact)));
    if let Some((t, _)) = nearest.filter(|(t, _)| (position(*t, total, width) - x).abs() <= 4) {
        let mut labels = vec![];
        for (_, s) in events.iter().filter(|(tick, _)| tick == t) {
            if !labels.contains(&s.as_str()) {
                labels.push(s.as_str())
            }
        }
        (*t, labels.join("  •  "))
    } else {
        (exact, String::new())
    }
}
fn worker() {
    loop {
        thread::park();
        if EXIT.load(SeqCst) {
            break;
        }
        thread::sleep(Duration::from_millis(45));
        let Some((h, path, ms, id, session)) = REQUEST.lock().unwrap().take() else {
            continue;
        };
        let stale = || SESSION.load(SeqCst) != session || EXIT.load(SeqCst);
        if stale() {
            continue;
        }
        let mut cmd = Command::new(exe(0));
        cmd.args(["-nostdin","-v","error","-threads","1","-filter_threads","1","-ss",&format!("{:.3}",ms as f64/1000.),"-i",&path,"-an","-sn","-frames:v","1","-vf","scale=256:144:force_original_aspect_ratio=decrease,pad=256:144:(ow-iw)/2:(oh-ih)/2,format=bgr24","-threads","1","-f","rawvideo","pipe:1"]);
        let pixels = Arc::new(Mutex::new(Vec::new()));
        let dest = pixels.clone();
        live::run_decode(cmd, Instant::now(), stale, move |mut out| {
            let mut bytes = vec![0; BYTES];
            if out.read_exact(&mut bytes).is_ok() {
                *dest.lock().unwrap() = bytes
            }
        });
        let mut frame = FRAME.lock().unwrap();
        if !stale() {
            let bytes = std::mem::take(&mut *pixels.lock().unwrap());
            if bytes.is_empty() && TICKET.load(SeqCst) != id {
                continue;
            }
            *frame = Some((id, bytes));
            unsafe {
                PostMessageW(h as HWND, READY, id as usize, 0);
            }
        }
    }
}
#[cfg(test)]
pub unsafe fn check_preview(h: HWND) {
    let child = WINDOW.get();
    assert_ne!(IsWindowVisible(child), 0);
    assert_eq!(GetWindow(child, GW_OWNER), h);
    assert_eq!(
        FRAME.lock().unwrap().as_ref().map(|f| f.1.len()),
        Some(BYTES)
    );
    let (ms, _) = LABEL.with(|l| l.borrow().clone().unwrap());
    let ticket = TICKET.load(SeqCst);
    let (_, event) = target(500, ms * 2, 1000, &[(ms, "Kingslayer".into())]);
    show(
        h,
        View::window(h),
        500,
        &std::env::var("BITWISE_TEST_CLIP").unwrap(),
        ms,
        event,
    );
    assert_eq!(ticket, TICKET.load(SeqCst));
    UpdateWindow(child);
    let mut rect: RECT = zeroed();
    GetClientRect(child, &mut rect);
    let dc = GetDC(child);
    let background = rgb(0x0d1c2d);
    let has_label = (rect.bottom * 176 / 207..rect.bottom - 4)
        .any(|y| (12..rect.right / 2).any(|x| GetPixel(dc, x, y) != background));
    let pixel = GetPixel(dc, 3, 3);
    ReleaseDC(child, dc);
    assert_eq!(pixel, background);
    assert!(has_label);
}
pub fn caption() -> Option<String> {
    LABEL.with(|l| {
        l.borrow().as_ref().map(|(ms, s)| {
            format!(
                "{:02}:{:02}.{:03}  {}",
                ms / 60000,
                ms / 1000 % 60,
                ms % 1000,
                s
            )
        })
    })
}
pub unsafe fn hide() {
    if LABEL.take().is_some() {
        SESSION.fetch_add(1, SeqCst);
        TICKET.fetch_add(1, SeqCst);
        REQUEST.lock().unwrap().take();
        FRAME.lock().unwrap().take();
        let child = WINDOW.get();
        if !child.is_null() {
            ShowWindow(child, SW_HIDE);
        }
    }
}
pub unsafe fn close() {
    hide();
    let child = WINDOW.replace(null_mut());
    if !child.is_null() {
        DestroyWindow(child);
    }
}
pub unsafe fn show(h: HWND, v: View, x: i32, path: &str, ms: i64, event: String) {
    let mut child = WINDOW.get();
    if child.is_null() {
        let class = w("BitWiseSeekPreview");
        let mut wc: WNDCLASSW = zeroed();
        wc.lpfnWndProc = Some(popup);
        wc.hInstance = GetModuleHandleW(null());
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc);
        child = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT,
            class.as_ptr(),
            null(),
            WS_POPUP | WS_DISABLED,
            0,
            0,
            1,
            1,
            h,
            null_mut(),
            wc.hInstance,
            null(),
        );
        if child.is_null() {
            return;
        }
        WINDOW.set(child);
    }
    let changed = LABEL.with(|l| {
        l.borrow()
            .as_ref()
            .is_none_or(|(old, caption)| *old != ms || *caption != event)
    });
    let height = if event.is_empty() { 180 } else { 207 };
    let left = (x - 134).clamp(263, 263 + 736 + v.extra - 268);
    let decode = LABEL.with(|l| l.borrow().as_ref().is_none_or(|(old, _)| *old != ms));
    if changed {
        LABEL.replace(Some((ms, event)));
    }
    if decode {
        let id = TICKET.fetch_add(1, SeqCst).wrapping_add(1);
        *REQUEST.lock().unwrap() =
            Some((h as usize, path.to_owned(), ms, id, SESSION.load(SeqCst)));
        WORKER
            .get_or_init(|| thread::spawn(worker).thread().clone())
            .unpark();
    }
    if !changed && IsWindowVisible(child) != 0 {
        return;
    }
    let mut pt = POINT {
        x: v.x + left * v.w / 1060,
        y: v.y + (509 + v.tall - height) * v.h / 690,
    };
    ClientToScreen(h, &mut pt);
    SetWindowPos(
        child,
        HWND_TOP,
        pt.x,
        pt.y,
        268 * v.w / 1060,
        height * v.h / 690,
        SWP_NOACTIVATE | SWP_SHOWWINDOW,
    );
    if changed {
        InvalidateRect(child, null(), 0);
    }
}
pub unsafe fn ready(id: usize) {
    let child = WINDOW.get();
    if !child.is_null()
        && FRAME
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|f| f.0 as usize == id)
    {
        InvalidateRect(child, null(), 0);
    }
}
unsafe fn draw(dc: HDC, r: RECT) {
    let c = Canvas { dc };
    let Some((ms, label)) = LABEL.with(|l| l.borrow().clone()) else {
        return;
    };
    let height = if label.is_empty() { 180 } else { 207 };
    let saved = SaveDC(c.dc);
    SetMapMode(c.dc, MM_ANISOTROPIC);
    SetWindowExtEx(c.dc, 268, height, null_mut());
    SetViewportExtEx(c.dc, r.right, r.bottom, null_mut());
    SetBkMode(c.dc, TRANSPARENT as i32);
    c.rect(0, 0, 268, height, 0x0d1c2d, 0);
    let frame = FRAME.lock().unwrap();
    let img = frame.as_ref();
    if let Some((_, data)) = img.filter(|(_, data)| data.len() == BYTES) {
        let mut info: BITMAPINFO = zeroed();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = 256;
        info.bmiHeader.biHeight = -144;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 24;
        SetStretchBltMode(c.dc, HALFTONE as i32);
        StretchDIBits(
            c.dc,
            6,
            6,
            256,
            144,
            0,
            0,
            256,
            144,
            data.as_ptr().cast(),
            &info,
            DIB_RGB_COLORS,
            SRCCOPY,
        );
    } else {
        c.text(
            55,
            65,
            200,
            14,
            DIM,
            if img.is_some() {
                "Preview unavailable"
            } else {
                "Loading preview…"
            },
            false,
        );
    }
    c.text(
        12,
        152,
        245,
        15,
        MINT,
        &format!("{:02}:{:02}.{:03}", ms / 60000, ms / 1000 % 60, ms % 1000),
        true,
    );
    if img.is_some_and(|(id, _)| *id != TICKET.load(SeqCst)) {
        c.text(168, 152, 95, 13, DIM, "Updating…", false);
    }
    if !label.is_empty() {
        c.text(12, 176, 246, 14, 0xffc164, &label, true);
    }
    RestoreDC(c.dc, saved);
}

#[test]
fn seek_and_accounting() {
    let events = vec![
        (3000, "Kingslayer".into()),
        (3000, "Headshot".into()),
        (3020, "Kill".into()),
    ];
    assert_eq!(
        target(299, 10000, 1000, &events),
        (3000, "Kingslayer  •  Headshot".into())
    );
    assert_eq!(target(302, 10000, 1000, &events).0, 3020);
    assert_eq!(target(450, 10000, 1000, &events), (4500, String::new()));
    assert!(
        hud::Report::award("Kingslayer")
            && !hud::Report::award("Headshot")
            && !hud::Report::award("Equipment destroyed")
            && !hud::Report::award("UAV")
    );
    let mut d = Data::default();
    trim::credit(&mut d, "one", "a", 120, 60);
    trim::credit(&mut d, "one", "a", 120, 70);
    trim::credit(&mut d, "two", "b", 120, 130);
    assert_eq!(trim::totals(&d), (120, 60));
    d.jobs.push(Job {
        status: "Saved".into(),
        output: "c".into(),
        before: 200,
        after: 100,
        ..Default::default()
    });
    trim::credit(&mut d, "three", "c", 100, 50);
    assert_eq!(trim::totals(&d), (120, 110));
}
