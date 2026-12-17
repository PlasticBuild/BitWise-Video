//! Lossless copy of the playing file. No encoding or history entry.
use super::*;
use std::io;
use std::os::windows::fs::OpenOptionsExt;
pub const FINISHED: u32 = WM_APP + 44;
static BUSY: AtomicBool = AtomicBool::new(false);
static RESULT: Mutex<Option<Result<String, String>>> = Mutex::new(None);

pub fn busy() -> bool {
    BUSY.load(SeqCst)
}

unsafe fn destination(h: HWND, source: &Path) -> R<Option<String>> {
    use windows::{
        core::PCWSTR,
        Win32::{System::Com::*, UI::Shell::*},
    };
    let extension = source
        .extension()
        .and_then(|x| x.to_str())
        .ok_or("Missing video extension")?;
    let stem = source
        .file_stem()
        .ok_or("Missing video name")?
        .to_string_lossy();
    let dialog: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
    dialog.SetOptions(
        FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_NOCHANGEDIR | FOS_NOREADONLYRETURN,
    )?;
    dialog.SetTitle(PCWSTR(w("Export a copy of the full video").as_ptr()))?;
    dialog.SetOkButtonLabel(PCWSTR(w("Export").as_ptr()))?;
    dialog.SetDefaultExtension(PCWSTR(w(extension).as_ptr()))?;
    dialog.SetFileName(PCWSTR(w(&format!("{stem} - Export.{extension}")).as_ptr()))?;
    if let Err(e) = dialog.Show(windows::Win32::Foundation::HWND(h)) {
        if e.code().0 as u32 == 0x800704c7 {
            return Ok(None);
        }
        return Err(e.into());
    }
    let raw = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
    let value = raw.to_string();
    CoTaskMemFree(Some(raw.0 as _));
    Ok(Some(value?))
}

fn copy_video(source: &str, dest: &str) -> R<()> {
    let output = Path::new(dest);
    let ext = |p: &Path| p.extension().map(|v| v.to_string_lossy().to_lowercase());
    if ext(output) != ext(Path::new(source)) {
        return Err("Keep the original video extension. Use Convert to change formats.".into());
    }
    if output.try_exists()? {
        return Err("That file already exists. Choose a new filename to keep both files.".into());
    }
    let mut input = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(source)?;
    let size = input.metadata()?.len();
    let staging = output.with_file_name(format!(
        ".bitwise-export-{}-{}.tmp",
        std::process::id(),
        now()
    ));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .open(&staging)?;
    let copy = (|| -> io::Result<()> {
        if io::copy(&mut input, &mut file)? != size {
            return Err(io::Error::other("Incomplete export"));
        }
        file.sync_all()
    })();
    drop(file);
    // Publish only after a full copy. MoveFileExW with no replace flag protects racing destinations.
    let result = copy
        .map_err(|e| -> Box<dyn std::error::Error> { Box::new(e) })
        .and_then(|_| move_new(&staging.to_string_lossy(), output));
    if result.is_err() {
        let _ = fs::remove_file(&staging);
    }
    result
}
fn export_file(source: &str, dest: &str) -> R<()> {
    copy_video(source, dest)?;
    let mut s = state().lock().unwrap();
    if source_rule(&s.d.rules, dest).is_some() {
        let k = key(dest)?;
        if !s.d.seen.contains(&k) {
            s.d.seen.push(k);
            save(&mut s);
        }
        if !s.error.is_empty() {
            return Err("Copy saved, but the watched folder exclusion could not be saved.".into());
        }
    }
    Ok(())
}
pub unsafe fn start(h: HWND, source: String) -> R<()> {
    if busy() {
        return Ok(());
    }
    let Some(dest) = destination(h, Path::new(&source))? else {
        return Ok(());
    };
    if BUSY.swap(true, SeqCst) {
        return Ok(());
    }
    let window = h as usize;
    if let Err(e) = thread::Builder::new()
        .name("video export".into())
        .spawn(move || {
            let result = export_file(&source, &dest)
                .map(|_| dest)
                .map_err(|e| e.to_string());
            *RESULT.lock().unwrap() = Some(result);
            PostMessageW(window as HWND, FINISHED, 0, 0);
        })
    {
        BUSY.store(false, SeqCst);
        return Err(e.into());
    }
    Ok(())
}
pub unsafe fn finished(h: HWND) {
    let Some(result) = RESULT.lock().unwrap().take() else {
        return;
    };
    BUSY.store(false, SeqCst);
    InvalidateRect(h, null(), 0);
    match result {
        Ok(path) => {
            msg(
                h,
                &format!("Video exported without re-encoding.\n\n{path}"),
                false,
            );
        }
        Err(e) => {
            msg(h, &format!("Export\n\n{e}"), false);
        }
    }
}
#[cfg(test)]
pub(super) fn test_playing_copy(source: &str) {
    let dir = std::env::temp_dir().join(format!(
        "bitwise-player-test-{}-{}",
        std::process::id(),
        now()
    ));
    fs::create_dir(&dir).unwrap();
    let output = dir.join(Path::new(source).file_name().unwrap());
    let dest = output.to_str().unwrap();
    copy_video(source, dest).unwrap();
    let digest = hash(source).unwrap();
    assert_eq!(hash(dest).unwrap(), digest);
    println!(
        "Export SHA-256 matched for {} bytes",
        fs::metadata(dest).unwrap().len()
    );
    fs::remove_file(dest).unwrap();
    fs::remove_dir(dir).unwrap();
}

#[test]
fn exact_copy_without_overwriting() {
    let dir = std::env::temp_dir().join(format!("bw-export-{}-{}", std::process::id(), now()));
    fs::create_dir(&dir).unwrap();
    let path = |n: &str| dir.join(n).to_string_lossy().into_owned();
    let source = path("input.mp4");
    let dest = path("a copy.mp4");
    fs::write(&source, [1, 2, 3, 4, 5]).unwrap();
    assert!(copy_video(&source, &source).is_err());
    assert!(copy_video(&source, &path("wrong.mkv")).is_err());
    copy_video(&source, &dest).unwrap();
    assert_eq!(hash(&source).unwrap(), hash(&dest).unwrap());
    fs::write(&dest, [7, 8]).unwrap();
    assert!(copy_video(&source, &dest).is_err());
    assert_eq!(fs::read(&dest).unwrap(), [7, 8]);
    assert_eq!(fs::read(&source).unwrap(), [1, 2, 3, 4, 5]);
    fs::remove_file(source).unwrap();
    fs::remove_file(dest).unwrap();
    fs::remove_dir(dir).unwrap();
}
