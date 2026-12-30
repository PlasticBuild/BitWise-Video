use super::*;
use std::os::windows::fs::OpenOptionsExt;
const WEEK: u64 = 7 * 86400;

#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct Entry {
    at: u64,
    volume: u32,
    index: u64,
    digest: String,
    expired: bool,
}
pub fn visible(j: &Job) -> bool {
    j.bin.as_ref().is_some_and(|e| !e.expired)
}
pub fn deadline(j: &Job) -> u64 {
    j.bin.as_ref().map_or(0, |e| e.at.saturating_add(WEEK))
}
pub fn remaining(j: &Job) -> String {
    let seconds = deadline(j).saturating_sub(now());
    let label = if seconds == 0 {
        "Awaiting removal".into()
    } else {
        format!("{}d {}h remaining", seconds / 86400, seconds / 3600 % 24)
    };
    format!("{label}   •   {}   •   {}", size(j.after), j.output)
}
fn location(path: &str, at: u64) -> String {
    format!("{path}.bitwise-bin-{at}")
}
fn identify(path: &str, at: u64, delete: bool) -> R<(fs::File, Entry)> {
    let mut options = fs::OpenOptions::new();
    options
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE);
    if delete {
        options.access_mode(GENERIC_READ | DELETE).share_mode(0);
    }
    let mut file = options.open(path)?;
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { zeroed() };
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    let index = ((info.nFileIndexHigh as u64) << 32) | info.nFileIndexLow as u64;
    if info.dwFileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY) != 0
        || info.nNumberOfLinks != 1
        || index == 0
    {
        return Err("Expected one regular local video file.".into());
    }
    let mut sha = Sha256::new();
    std::io::copy(&mut file, &mut sha)?;
    Ok((
        file,
        Entry {
            at,
            volume: info.dwVolumeSerialNumber,
            index,
            digest: format!("{:x}", sha.finalize()),
            expired: false,
        },
    ))
}
fn confirmed(path: &str, e: &Entry, delete: bool) -> R<fs::File> {
    let (handle, actual) = identify(path, e.at, delete)?;
    if &actual != e {
        return Err("The clip has changed. It was left untouched.".into());
    }
    Ok(handle)
}
pub fn store(i: usize, path: &str) -> R<()> {
    if !Path::new(path).is_absolute() {
        return Err("Invalid video location".into());
    }
    let (_guard, entry) = identify(path, now(), false)?;
    let dest = location(path, entry.at);
    let mut s = state().lock().unwrap();
    if !s
        .d
        .jobs
        .get(i)
        .is_some_and(|j| library::included(j) && j.output == path)
        || s.reviewing == Some(i)
        || s.d.jobs.iter().any(|j| {
            j.path.eq_ignore_ascii_case(path) && matches!(j.status.as_str(), "Queued" | "Running")
        })
    {
        return Err(
            "Clip unavailable or still processing. Try again after the job finishes.".into(),
        );
    }
    let k = key(path)?;
    if !review::results()
        .lock()
        .unwrap()
        .get(path)
        .is_some_and(|m| m.key == k)
    {
        return Err("The clip has changed since review. Review it again first.".into());
    }
    s.d.jobs[i].bin = Some(entry);
    if let Err(err) = persist(&s) {
        s.d.jobs[i].bin = None;
        return Err(err);
    }
    if let Err(err) = move_new(path, Path::new(&dest)) {
        s.d.jobs[i].bin = None;
        save(&mut s);
        return Err(err);
    }
    Ok(())
}
fn recover(path: &str, e: &Entry) -> R<()> {
    let from = location(path, e.at);
    if !Path::new(&from).try_exists()? {
        confirmed(path, e, false)?;
        return Ok(());
    }
    if Path::new(path).try_exists()? {
        return Err(
            "A file already occupies the original location. Move it first to avoid overwriting it."
                .into(),
        );
    }
    let _guard = confirmed(&from, e, false)?;
    move_new(&from, Path::new(path))
}
pub fn restore(i: usize) -> R<()> {
    let mut s = state().lock().unwrap();
    let j =
        s.d.jobs
            .get_mut(i)
            .filter(|j| visible(j))
            .ok_or("Clip unavailable")?;
    recover(&j.output, j.bin.as_ref().unwrap())?;
    j.bin = None;
    s.reviewed.retain(|&(idx, _)| idx != i);
    save(&mut s);
    Ok(())
}
fn remove_due(path: &str, e: &Entry, time: u64) -> R<()> {
    if e.at == 0 || e.expired || time < e.at.saturating_add(WEEK) {
        return Err("Not due".into());
    }
    let file = confirmed(&location(path, e.at), e, true)?;
    let disposition = FILE_DISPOSITION_INFO { DeleteFile: 1 };
    if unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileDispositionInfo,
            (&disposition as *const FILE_DISPOSITION_INFO).cast(),
            size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    } == 0
    {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}
pub fn expire() {
    let due: Vec<_> = state()
        .lock()
        .unwrap()
        .d
        .jobs
        .iter()
        .enumerate()
        .filter(|(_, j)| visible(j) && deadline(j) <= now())
        .map(|(i, j)| (i, j.output.clone(), j.bin.clone().unwrap()))
        .collect();
    for (i, path, e) in due {
        if EXIT.load(SeqCst) || blocked() {
            break;
        }
        if remove_due(&path, &e, now()).is_ok() {
            let mut s = state().lock().unwrap();
            if let Some(entry) =
                s.d.jobs
                    .get_mut(i)
                    .and_then(|j| j.bin.as_mut())
                    .filter(|v| **v == e)
            {
                entry.expired = true;
                save(&mut s)
            }
        }
    }
}
#[test]
fn bin_lifecycle() {
    let dir = std::env::temp_dir().join(format!("bw-bin-{}-{}", std::process::id(), now()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("clip.mp4");
    let p = path.to_str().unwrap();
    let t = now();
    let b = location(p, t);
    fs::write(p, b"clip").unwrap();
    let e = identify(p, t, false).unwrap().1;
    move_new(p, Path::new(&b)).unwrap();
    assert!(remove_due(p, &e, t + WEEK - 1).is_err());
    fs::write(p, b"new").unwrap();
    assert!(recover(p, &e).is_err());
    assert_eq!(fs::read(p).unwrap(), b"new");
    fs::remove_file(p).unwrap();
    recover(p, &e).unwrap();
    move_new(p, Path::new(&b)).unwrap();
    fs::write(&b, b"edit").unwrap();
    assert!(remove_due(p, &e, t + WEEK).is_err());
    fs::write(&b, b"clip").unwrap();
    remove_due(p, &e, t + WEEK).unwrap();
    fs::remove_dir(dir).unwrap();
}
