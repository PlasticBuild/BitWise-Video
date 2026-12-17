use super::*;
use windows_sys::Win32::{Networking::WinHttp::*, Security::Cryptography::*};
const REPO: &str = "https://github.com/PlasticBuild/BitWise-Video";
pub static BUSY: AtomicBool = AtomicBool::new(false);
static PENDING: Mutex<Option<(String, Vec<u8>, Vec<u8>)>> = Mutex::new(None);
pub static MSG: Mutex<String> = Mutex::new(String::new());
pub fn auto() -> bool {
    !home().join("updates-off").exists()
}
pub fn toggle() -> R<()> {
    let p = home().join("updates-off");
    if p.exists() {
        reset_prompts(&home())?;
        check(false);
    } else {
        fs::write(p, b"off")?
    }
    Ok(())
}
fn reset_prompts(dir:&std::path::Path)->R<()>{
 let skipped=dir.join("dismissed-release");
 if skipped.exists(){fs::remove_file(skipped)?;}
 fs::remove_file(dir.join("updates-off"))?;
 Ok(())
}
#[test]
fn restore_notifications(){
 let dir=std::env::temp_dir().join(format!("bitwise-notify-{}-{}",std::process::id(),now()));
 fs::create_dir(&dir).unwrap();
 fs::write(dir.join("updates-off"),b"off").unwrap();
 fs::write(dir.join("dismissed-release"),b"v2").unwrap();
 reset_prompts(&dir).unwrap();
 fs::remove_dir(dir).unwrap();
}
struct Http(*mut std::ffi::c_void);
impl Drop for Http {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                WinHttpCloseHandle(self.0);
            }
        }
    }
}
fn get(host: &str, path: &str, max: usize) -> R<Vec<u8>> {
    unsafe {
        let session = Http(WinHttpOpen(
            w("BitWiseVideo").as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        ));
        if session.0.is_null() {
            return Err("WinHTTP not available".into());
        }
        WinHttpSetTimeouts(session.0, 8000, 10000, 15000, 30000);
        let conn = Http(WinHttpConnect(session.0, w(host).as_ptr(), 443, 0));
        if conn.0.is_null() {
            return Err("Connection failed".into());
        }
        let req = Http(WinHttpOpenRequest(
            conn.0,
            w("GET").as_ptr(),
            w(path).as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE | WINHTTP_FLAG_REFRESH,
        ));
        if req.0.is_null()
            || WinHttpSendRequest(req.0, null(), 0, null(), 0, 0, 0) == 0
            || WinHttpReceiveResponse(req.0, null_mut()) == 0
        {
            return Err(std::io::Error::last_os_error().into());
        }
        let mut status = 0u32;
        let mut len = 4;
        WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            &mut status as *mut _ as _,
            &mut len,
            null_mut(),
        );
        if status != 200 {
            return Err(format!("GitHub returned HTTP {status}").into());
        }
        let mut bytes = vec![];
        let mut buf = [0u8; 16384];
        loop {
            let mut n = 0;
            if WinHttpReadData(req.0, buf.as_mut_ptr() as _, buf.len() as _, &mut n) == 0 {
                return Err("Incomplete download".into());
            }
            if n == 0 {
                break;
            }
            if bytes.len() + n as usize > max {
                return Err("Oversized release".into());
            }
            bytes.extend_from_slice(&buf[..n as usize]);
        }
        Ok(bytes)
    }
}
fn version(s: &str) -> R<[u32; 3]> {
    let mut v = [0; 3];
    let fields: Vec<_> = s.split('.').collect();
    if fields.len() != 3 {
        return Err("Unexpected tag".into());
    }
    for (i, t) in fields.iter().enumerate() {
        if !t.bytes().all(|x| x.is_ascii_digit()) {
            return Err("Invalid release".into());
        }
        v[i] = t.parse()?;
    }
    Ok(v)
}
pub fn valid(tag: &str, bin: &[u8], sig: &[u8]) -> bool {
    if sig.len() != 384 || !bin.starts_with(b"MZ") {
        return false;
    }
    let public = include_bytes!("public.blob");
    let hash = Sha256::digest(format!("{tag}|{:X}", Sha256::digest(bin)).as_bytes());
    unsafe {
        let mut alg = null_mut();
        let mut key = null_mut();
        if BCryptOpenAlgorithmProvider(&mut alg, BCRYPT_RSA_ALGORITHM, null(), 0) != 0 {
            return false;
        }
        let mut ok = false;
        if BCryptImportKeyPair(
            alg,
            null_mut(),
            BCRYPT_RSAPUBLIC_BLOB,
            &mut key,
            public.as_ptr(),
            public.len() as u32,
            0,
        ) == 0
        {
            let info = BCRYPT_PKCS1_PADDING_INFO {
                pszAlgId: BCRYPT_SHA256_ALGORITHM,
            };
            ok = BCryptVerifySignature(
                key,
                &info as *const _ as _,
                hash.as_ptr(),
                32,
                sig.as_ptr(),
                sig.len() as _,
                BCRYPT_PAD_PKCS1,
            ) == 0;
            BCryptDestroyKey(key);
        }
        BCryptCloseAlgorithmProvider(alg, 0);
        ok
    }
}
struct Offer{tag:String,never:bool}
static OFFER:Mutex<Option<Offer>>=Mutex::new(None);
static VISIBLE:AtomicBool=AtomicBool::new(false);
pub fn visible()->bool{VISIBLE.load(SeqCst)}
fn should_prompt(force:bool,enabled:bool,tag:&str,dismissed:&str)->bool{
 force || (enabled && tag!=dismissed)
}
#[test]
fn dismissal_scope(){
 assert!(!should_prompt(false,true,"v2","v2"));
 assert!(should_prompt(false,true,"v3","v2"));
 assert!(!should_prompt(false,false,"v3","v2"));
 assert!(should_prompt(true,false,"v2","v2"));
}
pub unsafe fn prompt(c:&Canvas,v:View){
 let offer=OFFER.lock().unwrap();
 let Some(o)=offer.as_ref()else{return};
 if !EDIT.is_null()||library::PLAYING.load(SeqCst)||live::DRAG{return}
 VISIBLE.store(true,SeqCst);
 HITS.with(|m|m.borrow_mut().clear());
 let x=355+v.extra/2;
 let y=210+v.tall/2;
 c.rect(x-3,y-3,546,276,0x0d1926,22);
 c.rect(x,y,540,270,PANEL,20);
 c.text(x+26,y+21,476,13,MINT,"SOFTWARE UPDATE",true);
 c.text(x+26,y+48,490,23,FG,&format!("BitWise Video {} is available",o.tag),true);
 c.text(x+26,y+92,488,15,FG,"Install the signed update after the current job finishes.",false);
 c.text(x+26,y+115,488,14,DIM,"BitWise will restart and resume your queue.",false);
 c.rect(x+27,y+159,20,20,if o.never{MINT}else{LINE},5);
 if o.never{c.text(x+30,y+157,20,15,0x102030,"✓",true);}
 c.text(x+57,y+155,280,16,live::blend(FG,MINT,live::amount(148)),"Never show again",false);
 hit(x+24,y+150,200,36,148);
 c.button(x+235,y+207,128,"Dismiss",false,147);
 c.button(x+376,y+207,138,"Update",true,146);
}
pub fn respond(id:i32)->R<()>{
 let mut slot=OFFER.lock().unwrap();
 let Some(o)=slot.as_mut()else{return Ok(())};
 if id==148{o.never=!o.never;return Ok(())}
 if o.never{fs::write(home().join("updates-off"),b"off")?;}
 if id==147{fs::write(home().join("dismissed-release"),&o.tag)?;}
 let tag=slot.take().unwrap().tag;
 VISIBLE.store(false,SeqCst);
 HITS.with(|m|m.borrow_mut().clear());
 if id==147{*MSG.lock().unwrap()=format!("{tag} dismissed. Check manually to update anytime.");}
 else{
 BUSY.store(true,SeqCst);
 *MSG.lock().unwrap()=format!("Downloading and verifying {tag}…");
 thread::spawn(move||{
 let result=download(&tag,false);
 let failed=result.is_err();
 let text=result.unwrap_or_else(|e|format!("Update failed: {e}"));
 *MSG.lock().unwrap()=text.clone();
 BUSY.store(false,SeqCst);
 if failed{unsafe{msg(null_mut(),&text,false);}}
 });
 }
 Ok(())
}
pub fn latest(test:bool)->R<String>{discover(test,false)}
fn discover(test:bool,force:bool)->R<String>{
    let data: Value = serde_json::from_slice(&get(
        "api.github.com",
        "/repos/PlasticBuild/BitWise-Video/releases/latest",
        1024 * 1024,
    )?)?;
    if data["draft"] != false || data["prerelease"] != false {
        return Err("Not a stable release".into());
    }
    let tag = data["tag_name"].as_str().ok_or("No release tag")?;
    let new = version(tag.strip_prefix('v').ok_or("Invalid release tag")?)?
        > version(env!("CARGO_PKG_VERSION"))?;
    if !test && !new {
        return Ok("You have the latest stable version.".into());
    }
if !test{
 let skipped=fs::read_to_string(home().join("dismissed-release")).unwrap_or_default();
 if should_prompt(force,auto(),tag,&skipped){
 *OFFER.lock().unwrap()=Some(Offer{tag:tag.into(),never:false});
 return Ok(format!("{tag} is available."));
 }
 return Ok(format!("{tag} was dismissed."));
}
download(tag,true)
}
fn download(tag:&str,test:bool)->R<String>{
    let url = format!("/PlasticBuild/BitWise-Video/releases/download/{tag}/BitWiseVideo.exe");
    let sig = get("github.com", &format!("{url}.sig"), 384)?;
    let bin = get("github.com", &url, 16 * 1024 * 1024)?;
    if !valid(tag, &bin, &sig) {
        return Err("Release signature rejected".into());
    }
    if test {
        return Ok(format!("Verified {tag} {:X}", Sha256::digest(&bin)));
    }
    *PENDING.lock().unwrap() = Some((tag.to_string(), bin, sig));
    Ok(format!("{tag} verified. Installing between jobs."))
}
pub fn check(force: bool) {
    if OFFER.lock().unwrap().is_some() || PENDING.lock().unwrap().is_some() || BUSY.swap(true, SeqCst) {
        return;
    }
    *MSG.lock().unwrap() = "Checking GitHub Releases…".into();
    thread::spawn(move || {
        let text = match discover(false,force) {
            Ok(t) => {
                let _ = fs::write(home().join("last-update-check"), now().to_string());
                t
            }
            Err(e) => format!("Check failed: {e}"),
        };
        *MSG.lock().unwrap() = text.clone();
        BUSY.store(false, SeqCst);
        if force && OFFER.lock().unwrap().is_none() && PENDING.lock().unwrap().is_none() {
            unsafe {
                msg(null_mut(), &text, false);
            }
        }
    });
}
pub fn schedule() {
    thread::spawn(|| loop {
        thread::sleep(Duration::from_secs(15));
        if EXIT.load(SeqCst) {
            break;
        }
        if auto() && !blocked() {
            let last = fs::read_to_string(home().join("last-update-check"))
                .ok()
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(0);
            if now().saturating_sub(last) >= 86400 {
                check(false)
            }
        }
        thread::sleep(Duration::from_secs(1800));
    });
}
fn install(tag: &str, bin: &[u8], sig: &[u8]) -> R<()> {
    let exe = std::env::current_exe()?;
    let temp = exe.with_extension("download");
    let old = exe.with_extension("previous");
    let mut f = fs::File::create_new(&temp)?;
    f.write_all(bin)?;
    f.sync_all()?;
    drop(f);
    let _lock =
        std::os::windows::fs::OpenOptionsExt::share_mode(fs::OpenOptions::new().read(true), 5)
            .open(&temp)?;
    if !valid(tag, &fs::read(&temp)?, sig) {
        return Err("Signature mismatch".into());
    }
    fs::rename(&exe, &old)?;
    if let Err(e) = move_new(&temp.to_string_lossy(), &exe) {
        let _ = fs::rename(&old, &exe);
        return Err(e);
    }
    if let Err(e) = Command::new(&exe)
        .args(["--updated", &std::process::id().to_string()])
        .spawn()
    {
        let _ = fs::rename(&old, &exe);
        return Err(e.into());
    }
    Ok(())
}
pub fn swap() {
    if export::busy() || library::PLAYING.load(SeqCst) || PENDING.lock().unwrap().is_none()
        || EXIT.load(SeqCst)
        || studio::TASK.load(SeqCst)
        || blocked()
    {
        return;
    }
    let mut guard = state().lock().unwrap();
    if guard.active.is_some() {
        return;
    }
    save(&mut guard);
    if !guard.error.is_empty() {
        return;
    }
    if let Some((tag, bin, sig)) = PENDING.lock().unwrap().take() {
        match install(&tag, &bin, &sig) {
            Ok(()) => EXIT.store(true, SeqCst),
            Err(e) => *MSG.lock().unwrap() = format!("Update failed: {e}"),
        }
    }
}
pub fn startup() {
    if std::env::args().nth(1).as_deref() == Some("--updated") {
        if let Some(pid) = std::env::args().nth(2).and_then(|x| x.parse::<u32>().ok()) {
            unsafe {
                let h = OpenProcess(0x100000, 0, pid);
                if !h.is_null() {
                    WaitForSingleObject(h, 15000);
                    CloseHandle(h);
                }
            }
        }
    }
}
#[test]
fn reject_invalid() {
    assert!(version("3.10.0").unwrap() > version("3.9.1").unwrap());
    assert!(version("2.1.2-rc").is_err());
    assert!(!valid("v1.0.0", b"MZ123", &[0; 384]))
}

pub unsafe fn draw(c: &Canvas) {
    c.rect(238, 104, 787, 179, 0x123337, 25);
    for i in 0..3 {
        c.rect(270 + i * 16, 181 - i * 10, 10, 21 + i * 20, MINT, 9)
    }
    c.text(340, 121, 650, 30, FG, "BitWise Video", true);
    c.text(341, 159, 445, 16, FG, "by PlasticBuild", true);
    c.button(808, 159, 188, "Donate on Ko-fi", true, 127);
    c.text(
        341,
        192,
        445,
        16,
        MINT,
        &format!(
            "Version {}    /    Windows x64    /    Rust",
            env!("CARGO_PKG_VERSION")
        ),
        true,
    );
    c.text(
        341,
        224,
        650,
        14,
        DIM,
        "Local video conversion and quality analysis with FFmpeg.",
        false,
    );
    c.rect(238, 297, 787, 205, PANEL, 23);
    c.text(258, 314, 660, 18, FG, "Software updates", true);
    c.text(
        258,
        352,
        740,
        14,
        DIM,
        "Get notified about new releases. Approved updates install between jobs.",
        false,
    );
    c.button(
        258,
        395,
        175,
        if BUSY.load(SeqCst) {
            "Checking…"
        } else {
            "Check for updates"
        },
        true,
        121,
    );
    c.button(
        446,
        395,
        196,
        if auto() {
            "Update prompts: On"
        } else {
            "Update prompts: Off"
        },
        false,
        122,
    );
    c.button(655, 395, 177, "GitHub releases", false, 123);
    let t = MSG.lock().unwrap();
    c.text(
        258,
        452,
        747,
        14,
        MINT,
        if t.is_empty() {
            "Your videos, history and settings stay on this PC."
        } else {
            &t
        },
        false,
    );
    c.button(238, 533, 164, "Source code", false, 124);
    c.button(415, 533, 170, "Windows startup", false, 125);
    c.button(598, 533, 153, "User guide", false, 126);
}
pub fn click(id: i32) -> R<()> {
    match id {
        121 => check(true),
        122 => toggle()?,
        123 => showfile(&format!("{REPO}/releases")),
        124 => showfile(REPO),
        127 => showfile("https://ko-fi.com/plasticbuild"),
        125 => {
            Command::new("explorer.exe")
                .arg("ms-settings:startupapps")
                .spawn()?;
        }
        126 => {
            Command::new("notepad.exe")
                .arg(std::env::current_exe()?.with_file_name("README.md"))
                .spawn()?;
        }
        _ => (),
    }
    Ok(())
}
