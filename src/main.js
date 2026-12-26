import { targets } from "./targets.js";

const { invoke, Channel } = window.__TAURI__.core;
const { open } = window.__TAURI__.dialog;
const { revealItemInDir } = window.__TAURI__.opener;
const { getCurrentWebview } = window.__TAURI__.webview;

const VIDEO_TYPES = ["mp4", "mov", "mkv", "webm", "avi", "m4v", "wmv", "flv", "mpg", "mpeg", "ts", "3gp"];

const $ = (id) => document.getElementById(id);

let target = targets[0];
let video = null; // { path, size } of the chosen file
let result = null; // { path, size } of the smaller copy
let progress = null; // 0 to 1 while working

function megabytes(bytes) {
  return `${+(bytes / 1e6).toFixed(1)} MB`;
}

function render() {
  const working = progress !== null;
  const fits = video && video.size <= target.limit;

  // The box covers the same share of the stage as the new file does of the old one.
  let share = video ? 1 : 0;
  if (working) share = 1 - progress * (1 - target.limit / video.size);
  if (result) share = result.size / video.size;
  $("box").style.setProperty("--side", Math.sqrt(share));

  if (video) {
    $("label").textContent = working ? `${Math.floor(progress * 100)}%` : megabytes((result ?? video).size);
    $("name").textContent = (result ?? video).path.split(/[\\/]/).pop();
  }
  document.body.classList.toggle("has-video", Boolean(video));
  $("stage").disabled = working;
  $("targets").disabled = working;

  $("go").disabled = !video || (fits && !result);
  $("go").textContent = result
    ? "Show in folder"
    : working
      ? "Cancel"
      : fits
        ? `Already fits on ${target.name}`
        : `Shrink to ${megabytes(target.limit)}`;
}

async function choose(path) {
  if (!path || progress !== null) return;
  $("message").textContent = "";
  try {
    const { size } = await invoke("probe", { path });
    video = { path, size };
    result = null;
  } catch (error) {
    $("message").textContent = error;
  }
  render();
}

async function shrink() {
  const channel = new Channel();
  channel.onmessage = (done) => {
    if (progress === null) return;
    progress = Math.min(done, 1);
    render();
  };

  $("message").textContent = "";
  progress = 0;
  render();
  try {
    result = await invoke("shrink", { path: video.path, limit: target.limit, progress: channel });
    $("message").textContent = `Down from ${megabytes(video.size)}. Saved next to the original.`;
  } catch (error) {
    $("message").textContent = error;
  }
  progress = null;
  render();
}

for (const option of targets) {
  const label = document.createElement("label");
  const radio = Object.assign(document.createElement("input"), {
    type: "radio",
    name: "target",
    checked: option === target,
  });
  radio.addEventListener("change", () => {
    target = option;
    result = null;
    $("message").textContent = "";
    render();
  });
  const limit = document.createElement("small");
  limit.textContent = megabytes(option.limit);
  label.append(radio, option.name, limit);
  $("targets").append(label);
}

$("stage").addEventListener("click", async () => {
  choose(await open({ filters: [{ name: "Video", extensions: VIDEO_TYPES }] }));
});
$("go").addEventListener("click", () => {
  if (result) revealItemInDir(result.path);
  else if (progress !== null) invoke("cancel");
  else shrink();
});

getCurrentWebview().onDragDropEvent(({ payload }) => {
  document.body.classList.toggle("dragging", payload.type === "enter" || payload.type === "over");
  if (payload.type === "drop") choose(payload.paths[0]);
});

render();
