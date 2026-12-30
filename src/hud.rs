use super::*;
use windows::{
    Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap},
    Media::Ocr::OcrEngine,
    Storage::Streams::DataWriter,
};
#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct Report {
    pub events: Vec<(usize, String)>,
    pub samples: usize,
    #[serde(default)]
    pub accuracy_checked: bool,
    #[serde(default)]
    pub gameplay_checked: bool,
    #[serde(default)]
    pub banners_checked: bool,
    #[serde(default)]
    pub shots: Option<gun::Counts>,
    #[serde(default)]
    pub deaths: Vec<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) replay: Vec<usize>,
    #[serde(default)]
    pub accuracy: Option<u8>,
}
const FILTER: &str = "fps=2,scale=1920:1080:flags=fast_bilinear,crop=960:1080:480:0,format=gray";
pub fn scan(path: &str) -> R<Report> {
    let bytes = run_media(
        0,
        &[
            "-xerror",
            "-threads",
            "2",
            "-filter_threads",
            "1",
            "-i",
            path,
            "-map",
            "0:v:0",
            "-an",
            "-t",
            "180",
            "-vf",
            FILTER,
            "-frames:v",
            "360",
            "-threads",
            "1",
            "-f",
            "rawvideo",
            "pipe:1",
        ],
        false,
        Some(read_frames),
    )?;
    let mut report: Report = serde_json::from_slice(&bytes)?;
    if let Some(bf) = gun::profile(path) {
        review::scan_stage("Measuring ammo and hit markers");
        report.shots = Some(gun::scan(path, bf, &report.replay)?);
    }
    report.replay.clear();
    report.gameplay_checked = true;
    Ok(report)
}
pub fn read_frames(mut out: impl Read) -> std::io::Result<Vec<u8>> {
    unsafe {
        CoInitializeEx(null(), 0);
    }
    let result = read(&mut out).map_err(|e| std::io::Error::other(e.to_string()));
    unsafe {
        CoUninitialize();
    }
    result
}
fn read(out: &mut impl Read) -> R<Vec<u8>> {
    let engine = OcrEngine::TryCreateFromUserProfileLanguages()?;
    let mut report = Report::default();
    let mut last = HashMap::new();
    let mut previous = None;
    let mut frame = vec![0u8; 960 * 1080];
    let mut bitmap = Vec::new();
    for i in 0..360 {
        if out.read(&mut frame[..1])? == 0 {
            break;
        }
        out.read_exact(&mut frame[1..])?;
        bitmap.clear();
        for (x, y, h) in [
            (176, 0, 101),
            (176, 198, 116),
            (338, 392, 144),
            (0, 621, 170),
            (170, 952, 128),
        ] {
            for row in y..y + h {
                bitmap.extend_from_slice(&frame[row * 960 + x..row * 960 + x + 608]);
            }
            bitmap.resize(bitmap.len() + 608 * 14, 0);
        }
        let w = DataWriter::new()?;
        w.WriteBytes(&bitmap)?;
        let image = SoftwareBitmap::CreateCopyFromBuffer(
            &w.DetachBuffer()?,
            BitmapPixelFormat::Gray8,
            608,
            (bitmap.len() / 608) as i32,
        )?;
        let recognition = engine.RecognizeAsync(&image)?.get()?;
        review::frames(i as usize+1);
        let mut messages = vec![];
        for line in recognition.Lines()? {
            let text = line.Text()?.to_string().to_ascii_uppercase();
            let words=line.Words()?;
            if words.Size()? > 0 {
                messages.push((text,words.GetAt(0)?.BoundingRect()?));
            }
        }
        let death = messages.iter().any(|(text,_)| {
            let compact = text.replace(' ', "");
            compact == "KILLCAM"
                || compact.starts_with("KILLEDBY")
                || compact == "YOUWEREKILLED"
                || compact == "YOUAREDEAD"
                || compact.starts_with("YOUWEREKILLEDBY")
        });
        if death {
            if report.replay.last().is_none_or(|prev| i > prev + 12) {
                report.deaths.push(i);
            }
            report.replay.push(i);
        } else {
            for (text,rect) in messages {
                let top=rect.Y;
                // OCR rows are stacked crops. Only the medal banner and Battlefield badge strip count.
                let banner=(115.0..195.0).contains(&top) && (135.0..260.0).contains(&rect.X);
                let badge=(403.0..455.0).contains(&top) && rect.X<210.0;
                report.record(i, &text, &mut last,banner,badge);
            }
        }
        if i % 2 == 0 {
            let writer = DataWriter::new()?;
            writer.WriteBytes(&frame)?;
            let full = SoftwareBitmap::CreateCopyFromBuffer(
                &writer.DetachBuffer()?,
                BitmapPixelFormat::Gray8,
                960,
                1080,
            )?;
            let mut lines = Vec::new();
            for line in engine.RecognizeAsync(&full)?.get()?.Lines()? {
                lines.push(line.Text()?.to_string().to_ascii_uppercase());
            }
            let reading = accuracy_frame(&lines);
            if reading.is_some() && reading == previous {
                report.accuracy = reading;
            }
            previous = reading;
        }
        report.samples += 1;
    }
    report.banners_checked = true;
    report.accuracy_checked = true;
    Ok(serde_json::to_vec(&report)?)
}
fn accuracy_line(line: &str) -> Option<u8> {
    let s = line.trim();
    if let Some(raw) = s
        .strip_prefix("ACCURACY")
        .or_else(|| s.strip_prefix("SHOT ACCURACY"))
        .or_else(|| s.strip_prefix("WEAPON ACCURACY"))
    {
        let value = raw
            .trim_start_matches([' ', ':'])
            .strip_suffix('%')?
            .trim()
            .replace(',', ".");
        if !value.chars().all(|c| c.is_ascii_digit() || c == '.') {
            return None;
        }
        let percent = value.parse::<f32>().ok()?;
        return (0.0..=100.0)
            .contains(&percent)
            .then(|| percent.round() as u8);
    }
    None
}
fn reading(text: &str, label: &str) -> Option<u32> {
    text.trim()
        .strip_prefix(label)?
        .trim_start_matches([' ', ':'])
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|&n| n <= 9999)
}
pub(super) fn accuracy_frame(lines: &[String]) -> Option<u8> {
    let mut hits = None;
    let mut shots = None;
    let mut pct = None;
    for line in lines {
        if let Some(v) = accuracy_line(line) {
            if pct.replace(v).is_some() {
                return None;
            }
        } else if let Some(v) = reading(line, "HITS").or_else(|| reading(line, "SHOTS HIT")) {
            if hits.replace(v).is_some() {
                return None;
            }
        } else if let Some(v) = reading(line, "SHOTS FIRED") {
            if shots.replace(v).is_some() {
                return None;
            }
        }
    }
    if let (Some(h), Some(s)) = (hits, shots) {
        if s == 0 || h > s {
            return None;
        }
        let v = ((100 * h + s / 2) / s) as u8;
        if pct.is_some_and(|p| v.abs_diff(p) > 1) {
            return None;
        }
        return Some(v);
    }
    pct
}
#[derive(Default, Clone, Copy)]
pub struct Stats {
    kills: usize,
    multis: usize,
    awards: usize,
    bonus: usize,
    accuracy: Option<u8>,
    estimated: bool,
}
impl Stats {
    pub fn weight(self) -> u32 {
        (10 * self.kills + 6 * self.bonus + 2 * self.awards).min(100000) as u32
    }
    pub fn line(self) -> String {
        format!(
            "{} kill{}   •   {} multi   •   {} award{}",
            self.kills,
            if self.kills == 1 { "" } else { "s" },
            self.multis,
            self.awards,
            if self.awards == 1 { "" } else { "s" }
        )
    }
    pub fn columns(self) -> [(&'static str, String); 4] {
        [
            ("Kills", self.kills.to_string()),
            ("Multi", self.multis.to_string()),
            ("Awards", self.awards.to_string()),
            ("Acc.", self.accuracy()),
        ]
    }
    fn accuracy(self) -> String {
        self.accuracy.map_or("—".into(), |n| {
            if self.estimated {
                format!("~{n}%")
            } else {
                format!("{n}%")
            }
        })
    }
}
impl Report {
    pub fn stats(&self) -> Stats {
        let mut stats = Stats {
            kills: self.kills(),
            accuracy: self.shots.and_then(gun::Counts::accuracy).or(self.accuracy),
            estimated: self.shots.and_then(gun::Counts::accuracy).is_some(),
            ..Default::default()
        };
        let mut streak = None;
        let mut previous = 0;
        for (tick, label) in &self.events {
            let count = Self::multi(label);
            if count > 0 {
                if streak.is_some_and(|at| *tick <= at + 10) && count > previous {
                    stats.bonus += count - previous;
                } else {
                    stats.bonus += count - 1;
                    stats.multis += 1;
                }
                streak = Some(*tick);
                previous = count;
            } else if Self::award(label) {
                stats.awards += 1;
            }
        }
        stats
    }

    pub(super) fn record(&mut self, i: usize, text: &str, last: &mut HashMap<String, usize>, banner:bool, badge:bool) {
        let clean: String = text.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        let ordinal = clean.trim_end_matches("KILL").trim_end_matches("KIL");
        let number = ordinal.trim_end_matches(|c: char| c.is_ascii_alphabetic());
        let numbered = ordinal.len() < clean.len()
            && number.parse::<u8>().is_ok_and(|n| n > 0)
            && matches!(&ordinal[number.len()..], "ST" | "ND" | "RD" | "TH");
        let kind = match clean.as_str() {
            _ if numbered => "Kill",
            "KILL" | "ENEMYKILLED" => "Kill",
            "DOUBLEKILL" => "Double kill",
            "TRIPLEKILL" => "Triple kill",
            "QUADKILL" => "Quad kill",
            "MULTIKILL" => "Multi kill",
            "QUADFEED" => "Quad feed",
            "HEADSHOT" => "Headshot",
            "HEADSHOTX2" => "Headshot ×2",
            "HEADSHOTX3" => "Headshot ×3",
            "REVENGE" => "Revenge",
            "KINGSLAYER" => "Kingslayer",
            "LONGSHOT" => "Longshot",
            "BLOODTHIRSTY" => "Bloodthirsty",
            "POINTBLANK" => "Point blank",
            "SAVIOR" => "Savior",
            "AVENGER" => "Avenger",
            "EQUIPMENTDESTROYED" => "Equipment destroyed",
            "UAV" => "UAV",
            "GROUNDED" => "Grounded",
            "FURYKILL" => "Fury kill",
            "MEGAKILL" => "Mega kill",
            "RUTHLESS" => "Ruthless",
            "BUZZKILL" => "Buzzkill",
            "FIRSTBLOOD" => "First blood",
            "COMEBACK" => "Comeback",
            "SPEARHEAD" if badge => "Spearhead",
            "PROTECTOR" if badge => "Protector",
            _ => return,
        };
        if Self::award(kind) {
            let confirmed = if matches!(kind,"Spearhead"|"Protector") {badge} else {banner};
            let notice=format!("HUD · {kind}");
            let recent=last.insert(kind.into(),i).is_some_and(|prev|i.saturating_sub(prev)<=3);
            if confirmed {
                if let Some((_,label))=self.events.iter_mut().rev()
                    .take_while(|(at,_)| i.saturating_sub(*at)<=12)
                    .find(|(_,s)|s==kind || *s==notice) {
                    if *label==notice {
                        *label=kind.into();
                        return;
                    }
                }
                if !recent {self.events.push((i,kind.into()));}
                return;
            }
            if recent {return;}
            self.events.push((i,notice));
            return;
        }
        let id = if numbered { number } else { kind };
        if last.insert(id.into(), i).is_some_and(|prev| i - prev <= 3) {
            return;
        }
        self.events.push((i, kind.into()))
    }
    pub fn award(label:&str)->bool{
        matches!(label,"Kingslayer"|"Revenge"|"Longshot"|"Bloodthirsty"|"Point blank"|"Savior"|"Avenger"|"Grounded"|"Ruthless"|"Buzzkill"|"First blood"|"Comeback"|"Quad feed"|"Spearhead"|"Protector")
    }
    pub fn notice(label:&str)->bool{
        !Self::award(label) && label!="Kill" && !label.starts_with("Headshot") && Self::multi(label)==0
    }
    pub fn multi(label: &str) -> usize {
        match label {
            "Double kill" => 2,
            "Triple kill" => 3,
            "Quad kill" | "Fury kill" => 4,
            "Mega kill" => 7,
            "Multi kill" => 2,
            _ => 0,
        }
    }
    pub fn kills(&self) -> usize {
        let mut total = 0;
        let mut last = None;
        let (mut notices, mut floor) = (0usize, 0usize);
        for (tick, label) in &self.events {
            let n = match label.as_str() {
                "Headshot" => 1,
                "Headshot ×2" => 2,
                "Headshot ×3" => 3,
                "Kill" => 1,
                s => Self::multi(s),
            };
            if n == 0 {
                continue;
            }
            if last.is_some_and(|at| *tick > at + 12) {
                total += notices.max(floor);
                notices = 0;
                floor = 0;
            }
            last = Some(*tick);
            if label == "Kill" {
                notices += 1
            }
            floor = floor.max(n);
        }
        total + notices.max(floor)
    }
    pub fn summary(&self) -> String {
        let kills = self.kills();
        let mut text = if kills > 0 {
            format!(
                "About {kills} {} detected.",
                if kills == 1 { "kill" } else { "kills" }
            )
        } else {
            "No clear kill notification detected.".into()
        };
        if let Some((at, label)) = self
            .events
            .iter()
            .filter(|(_, s)| Self::multi(s) > 0)
            .max_by_key(|(_, s)| Self::multi(s))
        {
            text.push_str(&format!(" {label} at {:02}:{:02}.", at / 120, at / 2 % 60));
        }
        if let Some((at, label)) = self
            .events
            .iter()
            .rev()
            .find(|(_, s)| s.starts_with("Headshot"))
        {
            text.push_str(&format!(" {label} at {:02}:{:02}.", at / 120, at / 2 % 60));
        }
        text
    }
}
