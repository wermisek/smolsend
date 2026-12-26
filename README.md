<img src="docs/logo.png" width="96" alt="">

# smolsend

You have a great clip, you drop it on Discord, and it's too big. Annoying.

So I'm making a small app for that. Drop the video or photo in, pick where you're sending it, and you get a copy that fits.

![A 61.4 MB video on the left, the same video at 19.4 MB on the right](docs/app.png)

Everything happens on your computer, nothing gets uploaded.

It's still early. For now it does videos and photos, and you have to build it yourself. Audio and normal downloads are next. iPhone HEIC photos don't work yet.

## Where it fits

Discord (20 MB), WhatsApp (64 MB), Messenger (100 MB) and Gmail (18 MB, because attachments grow when you send them).

These are the free account limits. If one is out of date, tell me or change it in [targets.js](src/targets.js).

## Does it look worse?

A bit, sometimes. Short clips look pretty much the same. If you squeeze a 10 minute video into 20 MB you will notice.

It tries to be smart about it though. It checks how much room there is per second, lowers the resolution only when it has to, and goes through the video twice so the busy scenes get more of the space.

Photos come out as JPG, or WebP if they have a transparent background. The location and other hidden info saved in a photo is left out of the copy.

## Try it

You need [Rust](https://rustup.rs), [Node](https://nodejs.org), [ffmpeg](https://ffmpeg.org) and whatever [Tauri needs](https://tauri.app/start/prerequisites/) on your system. Then:

```sh
npm install
npm run tauri dev
```

MIT license, do what you want with it.
