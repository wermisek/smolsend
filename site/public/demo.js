const box = document.querySelector("#box");
const slider = document.querySelector("#length");
const calm = matchMedia("(prefers-reduced-motion: reduce)").matches;

// a phone films about 1.5 MB per second in 1080p
const MB_PER_SECOND = 1.5;

// same idea as plan() in shrink.rs
function bestResolution(seconds, limit) {
  const bitrate = (limit * 8_000_000 * 0.97) / seconds;
  const audio = Math.min(Math.max(bitrate * 0.15, 32_000), 128_000);

  for (const height of [1080, 720, 480]) {
    const pixels = height * height * (16 / 9);
    if (bitrate - audio >= pixels * 30 * 0.04) return height;
  }
  return 360;
}

// goes from 10 s to 10 min, short clips get more of the slider
function getSeconds() {
  const seconds = 10 * 60 ** (slider.value / 100);
  const step = seconds < 60 ? 5 : 30;
  return Math.round(seconds / step) * step;
}

function formatTime(seconds) {
  if (seconds < 60) return `${seconds} s`;
  const minutes = Math.floor(seconds / 60);
  return seconds % 60 ? `${minutes} min 30 s` : `${minutes} min`;
}

let shown = 60;
let timer;

function countTo(target) {
  clearInterval(timer);
  timer = setInterval(() => {
    shown += (target - shown) * 0.2;
    if (calm || Math.abs(target - shown) < 0.05) {
      shown = target;
      clearInterval(timer);
    }
    document.querySelector("#after").textContent = `${+shown.toFixed(1)} MB`;
  }, 16);
}

function update() {
  const app = document.querySelector("[name=app]:checked");
  const name = app.parentElement.childNodes[1].textContent.trim();
  const limit = Number(app.value);
  const seconds = getSeconds();
  const before = Math.round(seconds * MB_PER_SECOND);
  const fits = before <= limit;
  const after = fits ? before : limit * 0.97;
  const resolution = bestResolution(seconds, limit);

  let verdict = `A phone video this long is about ${before} MB. `;
  if (fits) verdict += `It already fits on ${name}.`;
  else if (resolution === 1080) verdict += `The copy for ${name} stays in 1080p.`;
  else verdict += `The copy for ${name} drops from 1080p to ${resolution}p.`;

  document.querySelector("#verdict").textContent = verdict;
  document.querySelector("#time").textContent = formatTime(seconds);
  document.querySelector("#before").textContent = `${before} MB →`;
  document.querySelector("#before").hidden = fits;
  slider.setAttribute("aria-valuetext", formatTime(seconds));

  // square root, because it's the area that should match
  box.style.setProperty("--side", Math.sqrt(after / before));
  box.classList.toggle("worried", !fits && resolution < 720);
  countTo(after);
}

document.querySelector("#demo").addEventListener("input", update);

if (calm) {
  update();
} else {
  // start big, then squeeze
  box.style.setProperty("--side", 1);
  document.querySelector("#after").textContent = "60 MB";
  setTimeout(update, 700);

  // eyes follow the mouse
  addEventListener("pointermove", (event) => {
    for (const face of document.querySelectorAll(".face")) {
      const rect = face.getBoundingClientRect();
      const x = event.clientX - (rect.left + rect.width / 2);
      const y = event.clientY - (rect.top + rect.height / 2);
      const distance = Math.max(Math.hypot(x, y), 200);
      face.style.setProperty("--x", `${(x / distance) * 7}px`);
      face.style.setProperty("--y", `${(y / distance) * 5}px`);
    }
  });
}
