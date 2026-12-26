// The little drawings in "How it works". The photo one is just svg in the html.
const video = document.querySelector("#video");
const audio = document.querySelector("#audio");

const scenes = [34, 30, 40, 52, 118, 150, 136, 70, 38, 30, 34, 104, 160, 142, 64, 38];
const wave = [14, 26, 44, 30, 58, 72, 40, 22, 50, 80, 62, 34, 18, 46, 70, 54, 28, 60, 38, 16];

function add(parent, name, attributes) {
  const element = document.createElementNS("http://www.w3.org/2000/svg", name);
  for (const key in attributes) element.setAttribute(key, attributes[key]);
  parent.append(element);
  return element;
}

// every scene starts with the same space, then the busy ones get more
const average = scenes.reduce((a, b) => a + b) / scenes.length;
scenes.forEach((height, i) => {
  const bar = add(video, "rect", { class: "bar", x: 40 + i * 25.4, y: 200 - height, width: 17, height, rx: 5 });
  bar.style.setProperty("--start", average / height);
  bar.style.setProperty("--i", i);
});
add(video, "rect", { class: "scanner", x: 30, y: 24, width: 6, height: 186, rx: 3 });

// left and right channel, they end up on top of each other
for (const side of ["left", "right"]) {
  const channel = add(audio, "g", { class: side });
  wave.forEach((height, i) => {
    add(channel, "rect", { x: 44 + i * 20, y: 120 - height / 2, width: 11, height, rx: 5.5 });
  });
}

// play when scrolled to, replay on hover
const observer = new IntersectionObserver(
  (entries) => {
    for (const entry of entries) {
      if (entry.isIntersecting) entry.target.classList.add("play");
    }
  },
  { threshold: 0.9, rootMargin: "0px 0px -18% 0px" },
);

for (const drawing of document.querySelectorAll(".drawing")) {
  observer.observe(drawing);
  drawing.addEventListener("pointerenter", () => {
    const animations = drawing.getAnimations({ subtree: true });
    if (animations.every((a) => a.playState === "finished")) animations.forEach((a) => a.play());
  });
}
