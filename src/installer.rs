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

const ICON: &[u8] = include_bytes!("../BitWise.ico");
const GUIDE: &[u8] = include_bytes!("../README.md");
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
        &["libsvtav1", "libx265", "libx264", "libopus", "aac"],
    ) && supports(&d.join("ffprobe.exe"), "-version", &["ffprobe version"])
        && supports(
            &d.join("ffmpeg.exe"),
            "-filters",
            &["libvmaf", "extractplanes"],
        )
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
fn verified(file: &Path, expected: &str) -> R<bool> {
    if !file.try_exists()? {
        return Ok(false);
    }
    let mut sha = Sha256::new();
    io::copy(&mut fs::File::open(file)?, &mut sha)?;
    Ok(format!("{:x}", sha.finalize()) == expected)
}
fn download(dest: &Path, url: &str, expected: &str, limit: &str) -> R<()> {
    let sys = PathBuf::from(env::var_os("SystemRoot").ok_or("Windows directory unavailable")?)
        .join("System32");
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
            limit,
            "-o",
        ])
        .arg(dest)
        .arg(url)
        .output()?;
    if !out.status.success() {
        return Err(format!(
            "Download failed for {}. {}",
            dest.file_name().unwrap().to_string_lossy(),
            String::from_utf8_lossy(&out.stderr)
        )
        .into());
    }

    if !verified(dest, expected)? {
        return Err(format!("Checksum mismatch for {}", dest.display()).into());
    }
    Ok(())
}
fn unpack(temp: &Path, pkg: (&str, &str, &str)) -> R<()> {
    let sys = PathBuf::from(env::var_os("SystemRoot").ok_or("Windows directory unavailable")?)
        .join("System32");
    let zip = temp.join("package.zip");
    download(&zip, pkg.1, pkg.2, "180000000")?;
    if !cmd(&sys.join("tar.exe"))
        .arg("-xf")
        .arg(&zip)
        .arg("-C")
        .arg(temp)
        .status()?
        .success()
    {
        return Err("Could not extract tools.".into());
    }
    Ok(())
}
fn vision_files(dir: &Path, notify: &impl Fn(&str)) -> R<()> {
    fs::create_dir_all(dir)?;
    let stage = dir.join(format!("setup-{}", std::process::id()));
    fs::create_dir(&stage)?;
    let result = (|| -> R<()> {
        let system =
            PathBuf::from(env::var_os("SystemRoot").ok_or("Windows directory unavailable")?)
                .join("System32");
        if ["MSVCP140.dll", "VCRUNTIME140_1.dll", "VCRUNTIME140.dll"]
            .iter()
            .any(|file| !system.join(file).is_file())
        {
            if cfg!(test) {
                return Err("Missing Visual C++ runtime in test environment".into());
            }
            notify("Downloading and installing Microsoft Visual C++…");
            let exe = stage.join("VC_redist.x64.exe");
            download(&exe,"https://download.visualstudio.microsoft.com/download/pr/ced55bd0-7b56-4221-832d-ba87f2f40e8c/CC0FF0EB1DC3F5188AE6300FAEF32BF5BEEBA4BDD6E8E445A9184072096B713B/VC_redist.x64.exe","cc0ff0eb1dc3f5188ae6300faef32bf5beeba4bdd6e8e445a9184072096b713b","40000000")?;
            if !matches!(
                cmd(&exe)
                    .args(["/install", "/passive", "/norestart"])
                    .status()?
                    .code(),
                Some(0 | 3010)
            ) {
                return Err("Visual C++ installation did not complete. Run setup again.".into());
            }
        }
        let mut extracted = false;
        for variant in ["runtime", "vulkan"] {
            let target = dir.join(variant);
            fs::create_dir_all(&target)?;
            for line in include_str!("vision-sha.txt").lines() {
                let (name, sha) = line.split_once(' ').ok_or("Invalid runtime manifest")?;
                if variant == "runtime" && name == "ggml-vulkan.dll" {
                    continue;
                }
                let dest = target.join(name);
                if verified(&dest, sha)? {
                    continue;
                }
                if !extracted {
                    notify("Downloading and verifying CPU and Vulkan tools (32 MB)…");
                    unpack(&stage,("llama","https://github.com/ggml-org/llama.cpp/releases/download/b13839/llama-b13839-bin-win-vulkan-x64.zip","9edaad3924874f90aef9e6936167910b875b4f86d6e39ce1a384f514e73e2f19"))?;
                    extracted = true;
                }
                let source = stage.join(name);
                if !verified(&source, sha)? {
                    return Err(format!("Runtime verification failed for {name}").into());
                }
                let next = stage.join("ready.tmp");
                fs::hard_link(&source, &next).or_else(|_| fs::copy(&source, &next).map(|_| ()))?;
                fs::rename(next, dest)?;
            }
        }
        if !cmd(&dir.join("runtime/llama-mtmd-cli.exe"))
            .arg("--version")
            .output()?
            .status
            .success()
        {
            return Err("The local AI runtime could not start on this PC.".into());
        }
        let base="https://huggingface.co/Qwen/Qwen3-VL-2B-Instruct-GGUF/resolve/52d6c8ffea26cc873ac5ad116f8631268d7eb503";
        for (name, remote, sha, msg) in [
            (
                "model.gguf",
                "Qwen3VL-2B-Instruct-Q4_K_M.gguf",
                "089d75c52f4b7ffc56ba998ffc50aae89fcafc755f9e7208aacca281dca6c2ae",
                "Downloading and verifying Qwen3-VL 2B (1.11 GB)…",
            ),
            (
                "vision.gguf",
                "mmproj-Qwen3VL-2B-Instruct-Q8_0.gguf",
                "f9a68fabba69c3b81e153367b2c7521030b0fa8bb0de400c9599c8e6725f9c82",
                "Downloading and verifying the vision projector (445 MB)…",
            ),
        ] {
            let dest = dir.join(name);
            if verified(&dest, sha)? {
                continue;
            }
            notify(msg);
            let next = stage.join(name);
            download(&next, &format!("{base}/{remote}"), sha, "1200000000")?;
            fs::rename(next, dest)?;
        }
        Ok(())
    })();
    let _ = fs::remove_dir_all(stage);
    result
}
fn fetch(root: &Path, pkg: (&str, &str, &str)) -> R<PathBuf> {
    let temp = root.join(format!("setup-{}-{}", pkg.0, std::process::id()));
    fs::create_dir(&temp)?;
    let result = (|| -> R<PathBuf> {
        unpack(&temp, pkg)?;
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
// Include non-default installation directories registered by Windows applications.
fn registered_dirs(key: &str, field: &str) -> Vec<PathBuf> {
    use windows_sys::Win32::System::Registry::*;
    let mut dirs = Vec::new();
    for hive in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        let mut buf = vec![0u16; 32768];
        let mut len = (buf.len() * 2) as u32;
        let status = unsafe {
            RegGetValueW(
                hive,
                w(key).as_ptr(),
                w(field).as_ptr(),
                RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ,
                std::ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &mut len,
            )
        };
        if status != 0 {
            continue;
        }
        let value =
            String::from_utf16_lossy(&buf[..buf.iter().position(|v| *v == 0).unwrap_or(buf.len())]);
        for p in env::split_paths(&value) {
            if p.is_absolute() && !p.to_string_lossy().starts_with("\\\\") {
                dirs.push(p)
            }
        }
    }
    dirs
}
fn install(root: &Path, test: bool, vision: Option<&Path>, notify: impl Fn(&str)) -> R<()> {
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
    if let Ok(saved) = fs::read_to_string(root.join("media-paths.txt")) {
        let mut dirs = saved.lines().map(PathBuf::from);
        if let Some(d) = dirs.next().filter(|p| p.is_absolute()) {
            paths.push(d)
        }
        if let Some(d) = dirs.next().filter(|p| p.is_absolute()) {
            players.push(d)
        }
    }
    if !test {
        let pf = PathBuf::from(env::var_os("ProgramFiles").ok_or("Program Files unavailable")?);
        paths.extend([pf.join("ffmpeg/bin"), PathBuf::from(r"C:\ffmpeg\bin")]);
        paths.push(pf.join("Lian-Li/L-Connect 3/x64"));
        players.push(pf.join("VideoLAN/VLC"));
        players.extend(registered_dirs(r"SOFTWARE\VideoLAN\VLC", "InstallDir"));
        players.extend(registered_dirs(
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\vlc.exe",
            "Path",
        ));
        paths.extend(registered_dirs(
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\ffmpeg.exe",
            "Path",
        ));
        if let Some(base) = env::var_os("LOCALAPPDATA").map(PathBuf::from) {
            paths.push(base.join("Microsoft/WinGet/Links"));
            paths.push(base.join("Programs/ffmpeg/bin"));
            players.push(base.join("Programs/VideoLAN/VLC"));
        }
        if let Some(user) = env::var_os("USERPROFILE").map(PathBuf::from) {
            paths.push(user.join("scoop/apps/ffmpeg/current/bin"));
            players.push(user.join("scoop/apps/vlc/current"));
        }
        let dirs = env::split_paths(&env::var_os("PATH").unwrap_or_default())
            .filter(|p| p.is_absolute() && !p.to_string_lossy().starts_with("\\\\"))
            .collect::<Vec<_>>();
        paths.extend(dirs.clone());
        players.extend(dirs);
    }
    notify("Checking installed video tools…");
    let ff = if let Some(dir) = paths.into_iter().find(|p| tools(p)) {
        notify("Compatible FFmpeg and FFprobe found");
        dir
    } else {
        if test && vision.is_none() {
            return Err("No compatible FFmpeg in test folder".into());
        }
        notify("Downloading and verifying FFmpeg (105 MB)…");
        fetch(root, FF)?.join("bin")
    };
    let player = if let Some(dir) = players.into_iter().find(|p| vlc(p)) {
        notify("Compatible VLC found");
        dir
    } else {
        if test && vision.is_none() {
            return Err("No compatible VLC in test folder".into());
        }
        notify("Downloading and verifying VLC (80 MB)…");
        fetch(root, VLC)?
    };
    if let Some(dir) = vision {
        notify("Checking local AI files…");
        vision_files(dir, &notify)?;
    }
    notify("Installing BitWise Video and shortcuts…");
    let app_data = fs::read(env::current_exe()?)?;
    for (file, data) in [
        ("BitWise.ico", ICON),
        ("README.md", GUIDE),
        ("BitWiseVideo.exe", app_data.as_slice()),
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

fn in_install_dir(exe: &Path, base: &Path) -> bool {
    let target = base.join("Programs/BitWise Video/BitWiseVideo.exe");
    exe.as_os_str().eq_ignore_ascii_case(target.as_os_str())
        || matches!((exe.canonicalize(),target.canonicalize()),(Ok(a),Ok(b)) if a==b)
}
pub fn handle_launch() -> bool {
    if env::args_os().len() != 1 {
        return false;
    }
    let (Ok(exe), Some(base)) = (env::current_exe(), env::var_os("LOCALAPPDATA")) else {
        return false;
    };
    if in_install_dir(&exe, Path::new(&base)) {
        return false;
    }
    run_setup();
    true
}
#[test]
fn launch_modes() {
    let dir = Path::new(r"C:\Example\AppData\Local");
    assert!(in_install_dir(
        &dir.join("Programs/BitWise Video/BitWiseVideo.exe"),
        dir
    ));
    assert!(!in_install_dir(
        &dir.join("Downloads/BitWiseVideo.exe"),
        dir
    ));
}
fn run_setup() {
    unsafe {
        let title = w("BitWise Video Setup");
        let ask =
            |s: &str, flags: u32| MessageBoxW(null_mut(), w(s).as_ptr(), title.as_ptr(), flags);
        if ask("Install BitWise Video for this Windows account?\n\nSetup creates Desktop and Start menu shortcuts. Setup downloads missing FFmpeg, VLC, Qwen3-VL 2B and CPU/GPU runtime files (up to 1.8 GB). Windows may ask to install Microsoft Visual C++ if missing. AI analysis is optional and runs locally. Your existing media apps and video files stay in place.",MB_OKCANCEL|MB_ICONINFORMATION)!=IDOK{return}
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
            install(&dir, false, Some(&super::home().join("vision")), |s| {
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

#[test]
#[ignore = "downloads dependencies into an isolated installation"]
fn clean_installer() {
    let temp = env::temp_dir().join(format!("bw-clean-{}-{}", std::process::id(), super::now()));
    fs::create_dir(&temp).unwrap();
    let root = temp.join("app");
    let vision = temp.join("vision");
    install(&root, true, Some(&vision), |s| eprintln!("{s}")).unwrap();
    install(&root, true, Some(&vision), |s| {
        assert!(!s.contains("Downloading"))
    })
    .unwrap();
    assert!(root.join("BitWiseVideo.exe").is_file());
    fs::remove_dir_all(temp).unwrap();
}
#[test]
#[ignore]
fn install_existing_tools() {
    let temp = env::temp_dir().join(format!(
        "bw-installer-{}-{}",
        std::process::id(),
        super::now()
    ));
    fs::create_dir(&temp).unwrap();
    let root = temp.join("Programs/BitWise Video");
    fs::create_dir_all(&root).unwrap();
    let ff = env::var("BITWISE_FF_DIR").unwrap();
    let vlcdir = env::var("BITWISE_VLC_DIR").unwrap();
    assert!(tools(Path::new(&ff)));
    assert!(vlc(Path::new(&vlcdir)));
    fs::write(root.join("media-paths.txt"), format!("{ff}\n{vlcdir}")).unwrap();
    install(&root, true, None, |s| assert!(!s.contains("Downloading"))).unwrap();
    let bin = root.join("BitWiseVideo.exe");
    assert!(in_install_dir(&bin, &temp));
    assert_eq!(
        fs::read(&bin).unwrap(),
        fs::read(env::current_exe().unwrap()).unwrap()
    );
    assert!(root.join("BitWise Video.lnk").is_file());
    for name in [
        "BitWiseVideo.exe",
        "BitWise Video.lnk",
        "BitWise.ico",
        "media-paths.txt",
        "README.md",
    ] {
        fs::remove_file(root.join(name)).unwrap();
    }
    fs::remove_dir(root).unwrap();
    fs::remove_dir(temp.join("Programs")).unwrap();
    fs::remove_dir(temp).unwrap();
}
