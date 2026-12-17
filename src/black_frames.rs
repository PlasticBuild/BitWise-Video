//! Compare decoded display frames in order, including single-frame flashes.
use super::*;
use std::io::{BufRead, BufReader};

const BLACK: u8 = 98;

// Keep one byte per frame rather than buffering FFmpeg's text or decoded images.
pub(super) fn percentages(out: impl Read) -> std::io::Result<Vec<u8>> {
    let mut scores = Vec::new();
    let mut reader = BufReader::new(out);
    let mut line = String::new();
    let invalid =
        || std::io::Error::new(std::io::ErrorKind::InvalidData, "Invalid black-frame scan");
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            break;
        }
        let index = line
            .split_whitespace()
            .next()
            .and_then(|s| s.strip_prefix("frame:"))
            .and_then(|v| v.parse::<usize>().ok());
        if index != Some(scores.len()) {
            return Err(invalid());
        }
        line.clear();
        reader.read_line(&mut line)?;
        let score = line
            .trim()
            .strip_prefix("lavfi.blackframe.pblack=")
            .and_then(|s| s.parse::<u8>().ok())
            .filter(|&n| n <= 100)
            .ok_or_else(invalid)?;
        scores.push(score);
    }
    Ok(scores)
}
fn scan(path: &str, filter: &str, audio: bool) -> R<Vec<u8>> {
    // Convert both 8- and 10-bit video to limited-range 8-bit luminance.
    let vf=format!("{filter}scale=out_range=limited,format=yuv420p,blackframe=amount=0:threshold=32,metadata=print:key=lavfi.blackframe.pblack:file=-");
    let mut args = vec!["-xerror", "-i", path, "-map", "0:v:0", "-vf", &vf];
    if audio {
        args.extend(["-map", "0:a?"]);
    }
    args.extend(["-f", "null", "-"]);
    run_bytes(0, &args, true)
}
fn compare(source: &[u8], output: &[u8], expected: usize) -> R<()> {
    if expected == 0 || source.len() != expected || output.len() != expected {
        return Err(format!(
            "Incomplete black-frame check (source {}, export {}, expected {expected})",
            source.len(),
            output.len()
        )
        .into());
    }
    if let Some(i) = source
        .iter()
        .zip(output)
        .position(|(&a, &b)| b >= BLACK && a < BLACK)
    {
        return Err(format!(
            "New black frame at frame {} (source {}% dark, export {}% dark)",
            i + 1,
            source[i],
            output[i]
        )
        .into());
    }
    Ok(())
}
pub(super) fn verify(source: &str, export: &str, opt: &Opt, expected: usize) -> R<()> {
    let reference = scan(source, &transform(opt), false)?;
    let encoded = scan(export, "", true)?;
    compare(&reference, &encoded, expected)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "read-only check of BW_ORIGINAL and BW_EXPORT at unchanged frame rate"]
    fn check_local_pair() {
        STATE.set(Default::default()).ok().unwrap();
        let source = std::env::var("BW_ORIGINAL").unwrap();
        let export = std::env::var("BW_EXPORT").unwrap();
        let metadata = probe(&export, true).unwrap();
        let count = video(&metadata).unwrap()["nb_read_frames"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap();
        verify(&source, &export, &Opt::default(), count).unwrap();
        println!("Compared {count} frames");
    }
    #[test]
    fn single_flash_and_existing_fades() {
        assert!(compare(&[0, 99, 0], &[0, 100, 0], 3).is_ok());
        for i in 0..3 {
            let mut out = [0; 3];
            out[i] = 100;
            assert!(compare(&[0; 3], &out, 3).is_err());
        }
        assert!(compare(&[0, 100, 0], &[100, 0, 0], 3).is_err());
        assert!(compare(&[0], &[], 1).is_err());
        assert!(compare(&[], &[], 0).is_err());
    }
    #[test]
    fn reject_bad_metadata() {
        for s in [
            "frame:0\n",
            "frame:1\nlavfi.blackframe.pblack=0\n",
            "frame:0\nlavfi.blackframe.pblack=101\n",
        ] {
            assert!(percentages(s.as_bytes()).is_err());
        }
    }
    #[test]
    #[ignore = "isolated FFmpeg comparison"]
    fn black_frame_smoke() {
        STATE.set(Default::default()).ok().unwrap();
        let path = |n: &str| {
            Temp(
                std::env::temp_dir()
                    .join(format!("bitwise-check-{}-{n}.mkv", std::process::id()))
                    .to_string_lossy()
                    .into_owned(),
            )
        };
        let src = path("source");
        let good = path("good");
        let bad = path("bad");
        run(
            0,
            &[
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=320x180:r=30:d=2",
                "-vf",
                "drawbox=color=black:t=fill:enable='between(n,10,15)'",
                "-c:v",
                "ffv1",
                &src.0,
            ],
        )
        .unwrap();
        for (out, vf) in [
            (&good, "format=yuv420p10le"),
            (
                &bad,
                "drawbox=color=black:t=fill:enable='eq(n,37)',format=yuv420p10le",
            ),
        ] {
            run(0, &["-i", &src.0, "-vf", vf, "-c:v", "ffv1", &out.0]).unwrap();
        }
        verify(&src.0, &good.0, &Opt::default(), 60).unwrap();
        let e = verify(&src.0, &bad.0, &Opt::default(), 60)
            .unwrap_err()
            .to_string();
        assert!(e.contains("frame 38 "), "{e}");
        let resized = path("resized");
        let opt = Opt {
            height: 120,
            fps: 24,
            ..Default::default()
        };
        run(
            0,
            &[
                "-i",
                &src.0,
                "-vf",
                "scale=-2:120,fps=24",
                "-c:v",
                "ffv1",
                &resized.0,
            ],
        )
        .unwrap();
        verify(&src.0, &resized.0, &opt, 48).unwrap();
    }
}
