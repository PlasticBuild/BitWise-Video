#![windows_subsystem = "windows"]
use sha2::{Digest, Sha256};
use std::{
    env, fs, io,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    ptr::null_mut,
    sync::mpsc,
    time::Duration,
};
use windows::core::{Interface, PCWSTR};
use windows::Win32::{System::Com::*, UI::Shell::*};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
type R<T> = Result<T, Box<dyn std::error::Error>>;
const APP: &[u8] = include_bytes!("../../BitWiseVideo.exe");
const ICON: &[u8] = include_bytes!("../../BitWise.ico");
const GUIDE: &[u8] = include_bytes!("../../README.md");
const FF: (&str, &str, &str) = (
    "ffmpeg-9.1-full_build-shared",
    "https://github.com/GyanD/codexffmpeg/releases/download/9.1/ffmpeg-9.1-full_build-shared.zip",
    "d010a19b78d5eae62dca8d4c7f195acd56dae8ed6fb85f72821edd9437da2898",
);
const VLC: (&str, &str, &str) = (
    "vlc-3.0.23",
    "https://download.videolan.org/pub/videolan/vlc/3.0.23/win64/vlc-3.0.23-win64.zip",
    "992d19dbd0b8a7cde9167d2f7780b1ef6f92acc8a71acfa736101a21f35181e1",
);
fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn cmd(p: &Path) -> Command {
    let mut c = Command::new(p);
    c.creation_flags(0x08000000);
    c
}
fn supports(p: &Path, flag: &str, keys: &[&str]) -> bool {
    if !p.is_file() {
        return false;
    }
    cmd(p)
        .args(["-hide_banner", flag])
        .output()
        .is_ok_and(|out| {
            let text = String::from_utf8_lossy(&out.stdout);
            out.status.success() && keys.iter().all(|k| text.contains(k))
        })
}
fn tools(d: &Path) -> bool {
    supports(
        &d.join("ffmpeg.exe"),
        "-encoders",
        &["libsvtav1", "libx265", "libopus", "aac"],
    ) && supports(&d.join("ffprobe.exe"), "-version", &["ffprobe version"])
        && supports(&d.join("ffmpeg.exe"), "-filters", &["libvmaf"])
}
fn vlc(d: &Path) -> bool {
    d.join("libvlccore.dll").is_file()
        && d.join("plugins").is_dir()
        && fs::read(d.join("libvlc.dll")).is_ok_and(|b| {
            let Some(header) = b.get(60..64) else {
                return false;
            };
            let offset = u32::from_le_bytes(header.try_into().unwrap()) as usize;
            b.get(offset..offset + 6) == Some(b"PE\0\0\x64\x86")
                && b.windows(20).any(|s| s == b"libvlc_media_new_pat")
        })
}
fn fetch(root: &Path, pkg: (&str, &str, &str)) -> R<PathBuf> {
    let sys = PathBuf::from(env::var_os("SystemRoot").ok_or("Windows directory unavailable")?)
        .join("System32");
    let temp = root.join(format!("setup-{}-{}", pkg.0, std::process::id()));
    fs::create_dir(&temp)?;
    let zip = temp.join("package.zip");
    let result = (|| -> R<PathBuf> {
        let out = cmd(&sys.join("curl.exe"))
            .args([
                "-q",
                "--proto",
                "=https",
                "--proto-redir",
                "=https",
                "-fsSL",
                "--retry",
                "2",
                "--connect-timeout",
                "20",
                "--max-time",
                "900",
                "--max-filesize",
                "180000000",
                "-o",
            ])
            .arg(&zip)
            .arg(pkg.1)
            .output()?;
        if !out.status.success() {
            return Err(format!(
                "Download failed for {}. {}",
                pkg.0,
                String::from_utf8_lossy(&out.stderr)
            )
            .into());
        }
        let mut sha = Sha256::new();
        io::copy(&mut fs::File::open(&zip)?, &mut sha)?;
        if format!("{:x}", sha.finalize()) != pkg.2 {
            return Err("Download checksum mismatch. Setup stopped.".into());
        }
        if !cmd(&sys.join("tar.exe"))
            .arg("-xf")
            .arg(&zip)
            .arg("-C")
            .arg(&temp)
            .status()?
            .success()
        {
            return Err("Could not extract media tools.".into());
        }
        let dir = temp.join(pkg.0);
        if !(if pkg.0 == FF.0 {
            tools(&dir.join("bin"))
        } else {
            vlc(&dir)
        }) {
            return Err(format!("{} failed validation", pkg.0).into());
        }
        let target = root.join(pkg.0);
        fs::rename(dir, &target)?;
        Ok(target)
    })();
    let _ = fs::remove_dir_all(&temp);
    result
}
unsafe fn link(root: &Path, dir: &Path) -> R<()> {
    let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
    let wide = |p: &Path| w(&p.to_string_lossy());
    let dest = dir.join("BitWise Video.lnk");
    if dest.exists() {
        return Ok(());
    }
    l.SetPath(PCWSTR(wide(&root.join("BitWiseVideo.exe")).as_ptr()))?;
    l.SetWorkingDirectory(PCWSTR(wide(root).as_ptr()))?;
    l.SetIconLocation(PCWSTR(wide(&root.join("BitWise.ico")).as_ptr()), 0)?;
    l.cast::<IPersistFile>()?
        .Save(PCWSTR(wide(&dest).as_ptr()), true)?;
    Ok(())
}
fn install(root: &Path, test: bool, notify: impl Fn(&str)) -> R<()> {
    fs::create_dir_all(root)?;
    let app = root.join("BitWiseVideo.exe");
    if app.exists()
        && !test
        && unsafe { !FindWindowW(w("BitWiseVideo01").as_ptr(), std::ptr::null()).is_null() }
    {
        return Err(
            "BitWise Video is running. Exit it first, or update from About between jobs.".into(),
        );
    }
    let mut paths = vec![root.join(FF.0).join("bin"), root.join("tools")];
    let mut players = vec![root.join(VLC.0)];
    if !test {
        let pf = PathBuf::from(env::var_os("ProgramFiles").ok_or("Program Files unavailable")?);
        paths.extend([pf.join("ffmpeg/bin"), PathBuf::from(r"C:\ffmpeg\bin")]);
        players.push(pf.join("VideoLAN/VLC"));
        let dirs = env::split_paths(&env::var_os("PATH").unwrap_or_default())
            .filter(|p| p.is_absolute() && !p.to_string_lossy().starts_with("\\\\"))
            .collect::<Vec<_>>();
        paths.extend(dirs.clone());
        players.extend(dirs);
    }
    notify("Checking installed video tools…");
    let ff = if let Some(dir) = paths.into_iter().find(|p| tools(p)) {
        dir
    } else {
        notify("Downloading and verifying FFmpeg (105 MB)…");
        fetch(root, FF)?.join("bin")
    };
    let player = if let Some(dir) = players.into_iter().find(|p| vlc(p)) {
        dir
    } else {
        notify("Downloading and verifying VLC (80 MB)…");
        fetch(root, VLC)?
    };
    notify("Installing BitWise Video and shortcuts…");
    for (file, data) in [
        ("BitWise.ico", ICON),
        ("README.md", GUIDE),
        ("BitWiseVideo.exe", APP),
    ] {
        let dest = root.join(file);
        let tmp = root.join(format!("{file}.{}.tmp", std::process::id()));
        use std::io::Write;
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        drop(f);
        if fs::read(&tmp)? != data {
            return Err("Installed file verification failed".into());
        }
        fs::rename(tmp, dest)?;
    }
    fs::write(
        root.join("media-paths.txt"),
        format!("{}\n{}\n", ff.display(), player.display()),
    )?;
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        if test {
            link(root, root)?;
        } else {
            for folder in [FOLDERID_Desktop, FOLDERID_Programs] {
                let p = SHGetKnownFolderPath(&folder, KNOWN_FOLDER_FLAG(0), None)?;
                let d = PathBuf::from(p.to_string()?);
                CoTaskMemFree(Some(p.0.cast()));
                link(root, &d)?;
            }
        }
        CoUninitialize();
    }
    Ok(())
}

fn main() {
    unsafe {
        if cfg!(debug_assertions) && env::args().any(|x| x == "--sandbox") {
            let dir = env::current_dir().unwrap().join("sandbox");
            let r = install(&dir, true, |s| println!("{s}"));
            fs::write("setup-result.txt", format!("{r:?}")).unwrap();
            if r.is_err() {
                std::process::exit(1)
            }
            return;
        }
        let title = w("BitWise Video Setup");
        let ask =
            |s: &str, flags: u32| MessageBoxW(null_mut(), w(s).as_ptr(), title.as_ptr(), flags);
        if ask("Install BitWise Video for this Windows account?\n\nSetup creates Desktop and Start menu shortcuts. It downloads private copies of FFmpeg and VLC when compatible versions are missing (up to 185 MB). Your existing media apps and video files stay in place.",MB_OKCANCEL|MB_ICONINFORMATION)!=IDOK{return}
        let Some(base) = env::var_os("LOCALAPPDATA") else {
            return;
        };
        let root = PathBuf::from(base).join("Programs/BitWise Video");
        let view = CreateWindowExW(
            0,
            w("STATIC").as_ptr(),
            w("Preparing setup…").as_ptr(),
            WS_CAPTION | WS_VISIBLE | 1 | 0x200,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            530,
            125,
            null_mut(),
            null_mut(),
            null_mut(),
            std::ptr::null(),
        );
        let (tx, rx) = mpsc::channel::<String>();
        let dir = root.clone();
        let job = std::thread::spawn(move || {
            install(&dir, false, |s| {
                let _ = tx.send(s.into());
            })
            .map_err(|e| e.to_string())
        });
        while !job.is_finished() {
            let mut msg = std::mem::zeroed();
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if let Ok(label) = rx.recv_timeout(Duration::from_millis(70)) {
                SetWindowTextW(view, w(&label).as_ptr());
            }
        }
        DestroyWindow(view);
        match job.join() {
            Ok(Ok(())) => {
                if ask(
                    "BitWise Video is installed. Launch it now?",
                    MB_YESNO | MB_ICONINFORMATION,
                ) == IDYES
                {
                    let _ = Command::new(root.join("BitWiseVideo.exe"))
                        .current_dir(&root)
                        .spawn();
                }
            }
            Ok(Err(e)) => {
                ask(&format!("Setup could not finish.\n\n{e}"), MB_ICONERROR);
            }
            Err(_) => {
                ask("Setup failed.", MB_ICONERROR);
            }
        }
    }
}
