//! Fits a video under a size limit with ffmpeg.

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::{fs, thread};

use serde::Serialize;
use serde_json::Value;

/// Below this a video is mush at any resolution.
const MIN_VIDEO_BITRATE: f64 = 80_000.0;
/// Bits per pixel x264 needs before blocks become obvious.
const BITS_PER_PIXEL: f64 = 0.04;

#[derive(Debug, Clone, Serialize)]
pub struct Video {
    size: u64,
    seconds: f64,
    width: u32,
    height: u32,
    fps: f64,
    has_audio: bool,
}

#[derive(Debug, Serialize)]
pub struct Shrunk {
    path: PathBuf,
    size: u64,
}

/// The ffmpeg that is running right now, so it can be stopped from outside.
#[derive(Default)]
pub struct Job(Mutex<State>);

#[derive(Default)]
struct State {
    child: Option<Child>,
    cancelled: bool,
}

impl Job {
    pub fn cancel(&self) {
        let mut state = self.0.lock().unwrap();
        state.cancelled = true;
        if let Some(child) = &mut state.child {
            let _ = child.kill();
        }
    }
}

#[derive(Debug, PartialEq)]
struct Plan {
    video_bitrate: f64,
    audio_bitrate: f64,
    short_side: u32,
}

pub fn probe(path: &Path) -> Result<Video, String> {
    let output = tool("ffprobe")
        .args([
            "-v",
            "error",
            "-of",
            "json",
            "-show_format",
            "-show_streams",
        ])
        .arg(path)
        .output()
        .map_err(|e| format!("Could not start ffprobe: {e}"))?;
    let info: Value = serde_json::from_slice(&output.stdout).unwrap_or_default();
    let streams = info["streams"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();

    // Album covers show up as video streams too.
    let video = streams
        .iter()
        .find(|s| s["codec_type"] == "video" && s["disposition"]["attached_pic"] != 1);
    let seconds = info["format"]["duration"]
        .as_str()
        .and_then(|d| d.parse().ok());
    let (Some(video), Some(seconds)) = (video, seconds) else {
        return Err("This doesn't look like a video.".into());
    };

    Ok(Video {
        size: fs::metadata(path).map_err(|e| e.to_string())?.len(),
        seconds,
        width: video["width"].as_u64().unwrap_or(0) as u32,
        height: video["height"].as_u64().unwrap_or(0) as u32,
        fps: video["avg_frame_rate"]
            .as_str()
            .and_then(parse_fraction)
            .unwrap_or(30.0),
        has_audio: streams.iter().any(|s| s["codec_type"] == "audio"),
    })
}

/// Splits the size limit between picture and sound, and picks the largest
/// resolution that still looks good at that bitrate.
fn plan(video: &Video, limit: u64) -> Option<Plan> {
    // The container itself takes a few percent.
    let total = limit as f64 * 8.0 * 0.97 / video.seconds;
    let audio_bitrate = if video.has_audio {
        (total * 0.15).clamp(32_000.0, 128_000.0)
    } else {
        0.0
    };
    let video_bitrate = total - audio_bitrate;
    if video_bitrate < MIN_VIDEO_BITRATE {
        return None;
    }

    let original = video.width.min(video.height);
    let ratio = f64::from(video.width.max(video.height)) / f64::from(original);
    let looks_good = |side: u32| {
        let pixels = f64::from(side).powi(2) * ratio;
        video_bitrate >= pixels * video.fps * BITS_PER_PIXEL
    };
    let short_side = [original, 1440, 1080, 720, 480]
        .into_iter()
        .filter(|&side| side <= original)
        .find(|&side| looks_good(side))
        .unwrap_or(original.min(360));

    Some(Plan {
        video_bitrate,
        audio_bitrate,
        short_side,
    })
}

pub fn shrink(
    job: &Job,
    path: &Path,
    limit: u64,
    progress: impl Fn(f64),
) -> Result<Shrunk, String> {
    job.0.lock().unwrap().cancelled = false;
    let video = probe(path)?;
    if video.size <= limit {
        return Err("This video is already small enough.".into());
    }
    let plan = plan(&video, limit).ok_or("This video is too long to fit. Try cutting it first.")?;

    let output = free_name(path);
    let log = std::env::temp_dir().join(format!("smolsend-{}", std::process::id()));
    let result = encode(job, path, &output, &log, &video, plan, limit, progress);

    for end in ["-0.log", "-0.log.mbtree"] {
        let _ = fs::remove_file(format!("{}{end}", log.display()));
    }
    if result.is_err() {
        let _ = fs::remove_file(&output);
    }
    result.map(|size| Shrunk { path: output, size })
}

/// Two passes: the first one finds the hard scenes, the second one spends more bits on them.
#[allow(clippy::too_many_arguments)]
fn encode(
    job: &Job,
    input: &Path,
    output: &Path,
    log: &Path,
    video: &Video,
    mut plan: Plan,
    limit: u64,
    progress: impl Fn(f64),
) -> Result<u64, String> {
    let side = plan.short_side / 2 * 2;
    let filter =
        format!("scale='if(gt(iw,ih),-2,{side})':'if(gt(iw,ih),{side},-2)',format=yuv420p");
    let pass = |number: &str, bitrate: f64| {
        let mut command = tool("ffmpeg");
        command
            .args(["-v", "error", "-nostdin", "-y", "-progress", "pipe:1", "-i"])
            .arg(input)
            .args([
                "-map", "0:V:0", "-vf", &filter, "-c:v", "libx264", "-pass", number,
            ])
            .args(["-b:v", &format!("{bitrate:.0}")])
            // Without a cap, noisy footage can end up several times over the target.
            .args(["-maxrate", &format!("{:.0}", bitrate * 3.0)])
            .args(["-bufsize", &format!("{:.0}", bitrate * 6.0)])
            .arg("-passlogfile")
            .arg(log);
        command
    };

    let mut first = pass("1", plan.video_bitrate);
    first.args(["-an", "-f", "null", "-"]);
    run(job, first, |seconds| {
        progress(seconds / video.seconds * 0.4)
    })?;

    for _ in 0..3 {
        let mut second = pass("2", plan.video_bitrate);
        second
            .args(["-map", "0:a:0?", "-c:a", "aac", "-ac", "2"])
            .args([
                "-b:a",
                &format!("{:.0}", plan.audio_bitrate),
                "-movflags",
                "+faststart",
            ])
            .arg(output);
        run(job, second, |seconds| {
            progress(0.4 + seconds / video.seconds * 0.6)
        })?;

        let size = fs::metadata(output).map_err(|e| e.to_string())?.len();
        if size <= limit {
            return Ok(size);
        }
        plan.video_bitrate *= limit as f64 / size as f64 * 0.97;
    }
    Err("Could not get this video under the limit.".into())
}

/// Runs ffmpeg and reports how many seconds of video are done.
fn run(job: &Job, mut command: Command, progress: impl Fn(f64)) -> Result<(), String> {
    let mut state = job.0.lock().unwrap();
    if state.cancelled {
        return Err("Cancelled.".into());
    }
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Could not start ffmpeg: {e}"))?;

    // Read on its own thread, otherwise a chatty error blocks ffmpeg.
    let mut stderr = child.stderr.take().unwrap();
    let errors = thread::spawn(move || {
        let mut text = String::new();
        let _ = stderr.read_to_string(&mut text);
        text
    });
    let stdout = child.stdout.take().unwrap();
    state.child = Some(child);
    drop(state);

    for line in BufReader::new(stdout).lines().map_while(Result::ok) {
        if let Some(Ok(microseconds)) = line.strip_prefix("out_time_us=").map(str::parse::<f64>) {
            progress(microseconds / 1e6);
        }
    }

    let mut state = job.0.lock().unwrap();
    let mut child = state.child.take().unwrap();
    if child.wait().map_err(|e| e.to_string())?.success() {
        return Ok(());
    }
    if state.cancelled {
        return Err("Cancelled.".into());
    }
    let errors = errors.join().unwrap_or_default();
    Err(format!(
        "ffmpeg failed: {}",
        errors.lines().last().unwrap_or("no details")
    ))
}

fn tool(name: &str) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(name);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// clip.mov -> clip-smol.mp4, or clip-smol-2.mp4 if that one is taken.
fn free_name(path: &Path) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let first = path.with_file_name(format!("{stem}-smol.mp4"));
    let numbered = (2..).map(|n| path.with_file_name(format!("{stem}-smol-{n}.mp4")));
    std::iter::once(first)
        .chain(numbered)
        .find(|p| !p.exists())
        .unwrap()
}

/// ffprobe writes frame rates as "30000/1001".
fn parse_fraction(text: &str) -> Option<f64> {
    let (top, bottom) = text.split_once('/')?;
    let value = top.parse::<f64>().ok()? / bottom.parse::<f64>().ok()?;
    (value.is_finite() && value > 0.0).then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMIT: u64 = 20_000_000;

    fn full_hd(seconds: f64) -> Video {
        Video {
            size: 60_000_000,
            seconds,
            width: 1920,
            height: 1080,
            fps: 30.0,
            has_audio: true,
        }
    }

    #[test]
    fn short_clips_keep_their_resolution_and_long_ones_lose_some() {
        let side = |seconds| plan(&full_hd(seconds), LIMIT).unwrap().short_side;
        assert_eq!(side(30.0), 1080);
        assert_eq!(side(90.0), 720);
        assert_eq!(side(1000.0), 360);
    }

    #[test]
    fn never_scales_up() {
        let small = Video {
            width: 320,
            height: 240,
            ..full_hd(1000.0)
        };
        assert_eq!(plan(&small, LIMIT).unwrap().short_side, 240);
    }

    #[test]
    fn gives_up_on_very_long_videos() {
        assert_eq!(plan(&full_hd(7200.0), LIMIT), None);
    }

    #[test]
    fn shrinks_a_real_video() {
        let folder = std::env::temp_dir().join(format!("smolsend-test-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let input = folder.join("clip with spaces.mp4");
        let made = tool("ffmpeg")
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=1281x721:d=5,noise=alls=40:allf=t",
            ])
            .args([
                "-f",
                "lavfi",
                "-i",
                "sine=d=5",
                "-pix_fmt",
                "yuv444p",
                "-preset",
                "ultrafast",
            ])
            .arg(&input)
            .status()
            .unwrap();
        assert!(made.success());

        let limit = 1_000_000;
        assert!(probe(&input).unwrap().size > limit);
        let job = Job::default();
        let first = shrink(&job, &input, limit, |_| {}).unwrap();
        let second = shrink(&job, &input, limit, |_| {}).unwrap();
        assert!(
            first.size <= limit && first.size > limit / 2,
            "{} bytes",
            first.size
        );
        assert_ne!(first.path, second.path);

        let after = probe(&first.path).unwrap();
        assert!((after.seconds - 5.0).abs() < 0.2);
        assert!(after.has_audio);
        assert!(shrink(&job, &first.path, limit, |_| {}).is_err());

        // Stopping halfway leaves nothing behind.
        let files = || fs::read_dir(&folder).unwrap().count();
        let before = files();
        let stopped = shrink(&job, &input, limit, |done| {
            if done > 0.5 {
                job.cancel();
            }
        });
        assert_eq!(stopped.unwrap_err(), "Cancelled.");
        assert_eq!(files(), before);
        fs::remove_dir_all(folder).unwrap();
    }
}
