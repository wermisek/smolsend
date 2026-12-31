<img src="docs/logo.png" width="96" alt="">

# smolsend

You have a great clip, you drop it on Discord, and it's too big. Annoying.

So I'm making a small app for that. Drop the file in, pick where you're sending it, and you get a copy that fits. Hit Copy and paste it straight into the chat.

![A 61.4 MB video on the left, the same video at 19.4 MB on the right](docs/app.png)

Everything happens on your computer, nothing gets uploaded.

It does videos, photos and audio. It's still early, and iPhone HEIC photos don't work yet.

## Download

- [Windows](https://github.com/wermisek/smolsend/releases/latest/download/smolsend-windows.exe)
- Mac with an [Apple chip](https://github.com/wermisek/smolsend/releases/latest/download/smolsend-mac.dmg) or [Intel](https://github.com/wermisek/smolsend/releases/latest/download/smolsend-mac-intel.dmg)
- Linux as an [AppImage](https://github.com/wermisek/smolsend/releases/latest/download/smolsend-linux.AppImage) or a [deb](https://github.com/wermisek/smolsend/releases/latest/download/smolsend-linux.deb)

Nothing else to install.

### It says the app is not safe

Windows and macOS warn about apps from people who don't pay them for a certificate, and I don't.

On Windows click "More info", then "Run anyway". On a Mac try to open it once, then go to System Settings, Privacy & Security, and click "Open Anyway" at the bottom.

If you'd rather not, you can build it yourself, see below.

## Where it fits

Discord (20 MB), WhatsApp (64 MB), Messenger (100 MB) and Gmail (18 MB, because attachments grow when you send them).

These are the free account limits. If one is out of date, tell me or change it in [targets.js](src/targets.js).

## Does it look worse?

A bit, sometimes. Short clips look pretty much the same. If you squeeze a 10 minute video into 20 MB you will notice.

It tries to be smart about it though. It checks how much room there is per second, lowers the resolution only when it has to, and goes through the video twice so the busy scenes get more of the space.

Photos come out as JPG, or WebP if they have a transparent background. Hidden info saved in a photo, like the camera model, is left out of the copy.

Audio comes out as MP3. The title and artist stay, the cover doesn't.

Phones like to save where you were when you filmed or took a photo. The copy doesn't have that.

## Build it yourself

You need [Rust](https://rustup.rs), [Node](https://nodejs.org), [ffmpeg](https://ffmpeg.org) and whatever [Tauri needs](https://tauri.app/start/prerequisites/) on your system. Then:

```sh
npm install
npm run tauri dev
```

The downloads come with a small ffmpeg, made by [this script](scripts/build-ffmpeg.sh).

MIT license, do what you want with it. The ffmpeg inside the downloads is GPL, its source is next to them on the [releases page](https://github.com/wermisek/smolsend/releases).
