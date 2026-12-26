//! Fits a video, photo or sound under a size limit with ffmpeg.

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

/// Bitrates mp3 has, in kbit/s.
const MP3_BITRATES: [u32; 16] = [
    320, 256, 224, 192, 160, 128, 112, 96, 80, 64, 56, 48, 40, 32, 24, 16,
];

/// Phones save where a video or a recording was made, the copy should not.
const NO_LOCATION: [&str; 4] = ["-metadata", "location=", "-metadata", "location-eng="];

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
enum Kind {
    Video,
    Photo,
    Audio,
}

#[derive(Debug, Clone, Serialize)]
pub struct Media {
    size: u64,
    kind: Kind,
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

pub fn probe(path: &Path) -> Result<Media, String> {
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
    // Photos open as "png_pipe", "webp_pipe" and so on, except for jpg which is "image2".
    let format = info["format"]["format_name"].as_str().unwrap_or_default();
    let is_photo = format == "image2" || format.ends_with("_pipe");
    let has_audio = streams.iter().any(|s| s["codec_type"] == "audio");
    let (kind, seconds) = match (video, seconds) {
        (Some(_), _) if is_photo => (Kind::Photo, 0.0),
        (Some(_), Some(seconds)) => (Kind::Video, seconds),
        (None, Some(seconds)) if has_audio => (Kind::Audio, seconds),
        _ => return Err("This doesn't look like a video, photo or sound.".into()),
    };
    let video = video.unwrap_or(&Value::Null);

    Ok(Media {
        size: fs::metadata(path).map_err(|e| e.to_string())?.len(),
        kind,
        seconds,
        width: video["width"].as_u64().unwrap_or(0) as u32,
        height: video["height"].as_u64().unwrap_or(0) as u32,
        fps: video["avg_frame_rate"]
            .as_str()
            .and_then(parse_fraction)
            .unwrap_or(30.0),
        has_audio,
    })
}

/// Splits the size limit between picture and sound, and picks the largest
/// resolution that still looks good at that bitrate.
fn plan(video: &Media, limit: u64) -> Option<Plan> {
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
        return Err("This file is already small enough.".into());
    }
    match video.kind {
        Kind::Video => {}
        Kind::Photo => return shrink_photo(job, path, &video, limit, progress),
        Kind::Audio => return shrink_audio(job, path, video.seconds, limit, progress),
    }
    let plan = plan(&video, limit).ok_or("This video is too long to fit. Try cutting it first.")?;

    let output = free_name(path, "mp4");
    let log = std::env::temp_dir().join(format!("smolsend-{}", std::process::id()));
    let result = encode(job, path, &output, &log, &video, plan, limit, progress);

    for end in [
        "-0.log",
        "-0.log.mbtree",
        "-0.log.temp",
        "-0.log.mbtree.temp",
    ] {
        let _ = fs::remove_file(format!("{}{end}", log.display()));
    }
    if result.is_err() {
        let _ = fs::remove_file(&output);
    }
    result.map(|size| Shrunk { path: output, size })
}

/// Tries the best quality first. Once it would start to look bad, makes the photo smaller instead.
fn shrink_photo(
    job: &Job,
    input: &Path,
    photo: &Media,
    limit: u64,
    progress: impl Fn(f64),
) -> Result<Shrunk, String> {
    // jpg opens everywhere but can't be transparent. The scales are different too:
    // jpg goes from 2 (best) to 31, webp from 100 (best) to 0.
    let transparent = is_transparent(input)?;
    let (extension, pixels, option, qualities) = if transparent {
        ("webp", "yuva420p", "-quality", [95, 90, 82, 75])
    } else {
        ("jpg", "yuvj420p", "-q:v", [2, 3, 5, 8])
    };
    // The biggest side each format can store.
    let longest = if transparent { 16_383.0 } else { 65_500.0 };
    let start = (longest / f64::from(photo.width.max(photo.height))).min(1.0);

    let output = free_name(input, extension);
    let steps = [1.0, 0.8, 0.65, 0.5, 0.35, 0.25, 0.15].map(|step| step * start);
    let attempts = steps
        .iter()
        .flat_map(|scale| qualities.map(|quality| (scale, quality)));
    let total = steps.len() * qualities.len();

    let mut result = Err("Could not get this photo under the limit.".into());
    for (done, (scale, quality)) in attempts.enumerate() {
        progress(done as f64 / total as f64);
        let mut command = tool("ffmpeg");
        command
            .args(["-v", "error", "-nostdin", "-y", "-i"])
            .arg(input)
            .args(["-map", "0:v:0", "-frames:v", "1", "-update", "1"])
            .args([
                "-vf",
                &format!("scale='max(1,trunc(iw*{scale}))':-1:flags=lanczos"),
            ])
            .args(["-pix_fmt", pixels, option, &quality.to_string()])
            .arg(&output);
        let size = run(job, command, |_| {})
            .and_then(|()| fs::metadata(&output).map_err(|e| e.to_string()));
        match size {
            Ok(file) if file.len() > limit => continue,
            Ok(file) => result = Ok(file.len()),
            Err(error) => result = Err(error),
        }
        break;
    }
    if result.is_err() {
        let _ = fs::remove_file(&output);
    }
    result.map(|size| Shrunk { path: output, size })
}

/// Makes an mp3, since that one plays everywhere. The cover is left out, title and artist stay.
fn shrink_audio(
    job: &Job,
    input: &Path,
    seconds: f64,
    limit: u64,
    progress: impl Fn(f64),
) -> Result<Shrunk, String> {
    let room = limit as f64 * 8.0 * 0.99 / seconds / 1000.0;
    let output = free_name(input, "mp3");
    let mut result = Err("This is too long to fit. Try cutting it first.".into());

    // The first one nearly always fits, the rest are for files that lie about their length.
    for bitrate in MP3_BITRATES.into_iter().filter(|&b| f64::from(b) <= room) {
        // At low bitrates one clean channel sounds better than two bad ones.
        let channels = if bitrate < 64 { "1" } else { "2" };
        let mut command = tool("ffmpeg");
        command
            .args(["-v", "error", "-nostdin", "-y", "-progress", "pipe:1", "-i"])
            .arg(input)
            .args(["-map", "0:a:0", "-c:a", "libmp3lame", "-ac", channels])
            .args(["-b:a", &format!("{bitrate}k")])
            .args(NO_LOCATION);
        if bitrate < 32 {
            command.args(["-ar", "24000"]);
        }
        command.arg(&output);
        let size = run(job, command, |done| progress(done / seconds))
            .and_then(|()| fs::metadata(&output).map_err(|e| e.to_string()));
        match size {
            Ok(file) if file.len() > limit => continue,
            Ok(file) => result = Ok(file.len()),
            Err(error) => result = Err(error),
        }
        break;
    }
    if result.is_err() {
        let _ = fs::remove_file(&output);
    }
    result.map(|size| Shrunk { path: output, size })
}

/// Plenty of screenshots have an alpha channel with nothing transparent in it, so look at the pixels.
fn is_transparent(photo: &Path) -> Result<bool, String> {
    let output = tool("ffmpeg")
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(photo)
        .args(["-frames:v", "1", "-vf"])
        .arg(
            "format=rgba,alphaextract,signalstats,metadata=print:key=lavfi.signalstats.YMIN:file=-",
        )
        .args(["-f", "null", "-"])
        .output()
        .map_err(|e| format!("Could not start ffmpeg: {e}"))?;
    let text = String::from_utf8_lossy(&output.stdout);
    let lowest = text.lines().find_map(|line| line.split_once("YMIN="));
    Ok(lowest.is_some_and(|(_, alpha)| alpha.trim() != "255"))
}

/// Two passes: the first one finds the hard scenes, the second one spends more bits on them.
#[allow(clippy::too_many_arguments)]
fn encode(
    job: &Job,
    input: &Path,
    output: &Path,
    log: &Path,
    video: &Media,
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
            .args(NO_LOCATION)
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
    // Releases bring their own ffmpeg, during development it's the one you have installed.
    let bundled = std::env::current_exe()
        .map(|exe| exe.with_file_name(format!("smolsend-{name}{}", std::env::consts::EXE_SUFFIX)))
        .ok()
        .filter(|path| path.exists());
    #[allow(unused_mut)]
    let mut command = Command::new(bundled.unwrap_or_else(|| name.into()));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// clip.mov -> clip-smol.mp4, or clip-smol-2.mp4 if that one is taken.
fn free_name(path: &Path, extension: &str) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let first = path.with_file_name(format!("{stem}-smol.{extension}"));
    let numbered = (2..).map(|n| path.with_file_name(format!("{stem}-smol-{n}.{extension}")));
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

    fn full_hd(seconds: f64) -> Media {
        Media {
            size: 60_000_000,
            kind: Kind::Video,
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
        let small = Media {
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
    fn shrinks_photos_and_keeps_transparency() {
        let folder = std::env::temp_dir().join(format!("smolsend-photos-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let job = Job::default();
        let noise = "nullsrc=s=800x600,format=rgba,geq=r='random(1)*255':g='random(2)*255':b='random(3)*255'";
        // The alpha channel is there in both, but only one of them uses it.
        for (alpha, extension) in [("255", "jpg"), ("if(lt(X,400),0,255)", "webp")] {
            let input = folder.join(format!("50% off {extension}.png"));
            let made = tool("ffmpeg")
                .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
                .arg(format!("{noise}:a='{alpha}'"))
                .args(["-frames:v", "1", "-update", "1"])
                .arg(&input)
                .status()
                .unwrap();
            assert!(made.success());

            // The second limit is too tight for the full resolution.
            for (limit, full_size) in [(400_000, true), (30_000, false)] {
                let small = shrink(&job, &input, limit, |_| {}).unwrap();
                assert_eq!(small.path.extension().unwrap(), extension);
                assert!(
                    small.size <= limit && small.size == fs::metadata(&small.path).unwrap().len()
                );
                let after = probe(&small.path).unwrap();
                assert_eq!(after.kind, Kind::Photo);
                assert_eq!(after.width == 800, full_size, "{} wide", after.width);
                assert_eq!(is_transparent(&small.path).unwrap(), extension == "webp");
            }
            let before = fs::read_dir(&folder).unwrap().count();
            assert!(shrink(&job, &input, 100, |_| {}).is_err());
            assert_eq!(fs::read_dir(&folder).unwrap().count(), before);
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn shrinks_sound_even_with_a_cover() {
        let folder = std::env::temp_dir().join(format!("smolsend-sound-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let cover = folder.join("cover.png");
        let input = folder.join("song.flac");
        let ffmpeg = |args: &[&str], output: &Path| {
            let status = tool("ffmpeg")
                .args(["-v", "error", "-y"])
                .args(args)
                .arg(output)
                .status();
            assert!(status.unwrap().success());
        };
        ffmpeg(
            &[
                "-f",
                "lavfi",
                "-i",
                "color=red:s=64x64",
                "-frames:v",
                "1",
                "-update",
                "1",
            ],
            &cover,
        );
        let sound = [
            "-f",
            "lavfi",
            "-i",
            "anoisesrc=d=60",
            "-i",
            cover.to_str().unwrap(),
        ];
        let layout = ["-map", "0", "-map", "1", "-disposition:v", "attached_pic"];
        ffmpeg(&[&sound[..], &layout[..]].concat(), &input);

        let job = Job::default();
        // Room for 160, 40 and 16 kbit/s.
        for limit in [1_300_000, 320_000, 130_000] {
            let small = shrink(&job, &input, limit, |_| {}).unwrap();
            assert_eq!(small.path.extension().unwrap(), "mp3");
            assert!(
                small.size <= limit && small.size > limit * 3 / 4,
                "{} bytes",
                small.size
            );
            let after = probe(&small.path).unwrap();
            assert_eq!(after.kind, Kind::Audio);
            assert!((after.seconds - 60.0).abs() < 0.2);
        }
        let before = fs::read_dir(&folder).unwrap().count();
        assert!(shrink(&job, &input, 50_000, |_| {}).is_err());
        assert_eq!(fs::read_dir(&folder).unwrap().count(), before);
        fs::remove_dir_all(folder).unwrap();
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
            .args(["-metadata", "location=+52.2300+021.0100/"])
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

        let has_location = |path: &Path| {
            let bytes = fs::read(path).unwrap();
            bytes.windows(4).any(|part| part == b"loci")
        };
        assert!(has_location(&input) && !has_location(&first.path));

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
