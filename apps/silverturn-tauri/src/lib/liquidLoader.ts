// Liquid Glass loader enhancer. Upgrades any `.liquid-loader` the app renders
// into a swirl of glowing droplets (CSS-driven, self-cleaning). Pure DOM; it
// never touches app state or Tauri commands. Imported for side effect.

const COUNT = 18;

function enhance(loader: HTMLElement): void {
  if (loader.dataset.stEnhanced) return;
  loader.dataset.stEnhanced = "1";

  const rect = loader.getBoundingClientRect();
  const size = Math.max(rect.width || 0, rect.height || 0, 40);

  for (let i = 0; i < COUNT; i += 1) {
    const orb = document.createElement("span");
    orb.className = "st-orb";
    const ang = Math.random() * Math.PI * 2;
    const rad = (0.16 + Math.random() * 0.32) * size;
    orb.style.setProperty("--x", `${(Math.cos(ang) * rad).toFixed(1)}px`);
    orb.style.setProperty("--y", `${(Math.sin(ang) * rad).toFixed(1)}px`);
    orb.style.setProperty("--dx", `${((Math.random() - 0.5) * 0.55 * size).toFixed(1)}px`);
    orb.style.setProperty("--dy", `${((Math.random() - 0.5) * 0.55 * size).toFixed(1)}px`);
    orb.style.animationDuration = `${(2.2 + Math.random() * 2.6).toFixed(2)}s`;
    orb.style.animationDelay = `${(-Math.random() * 4).toFixed(2)}s`;
    loader.appendChild(orb);
  }
}

function scan(root: ParentNode): void {
  root.querySelectorAll<HTMLElement>(".liquid-loader").forEach(enhance);
}

function start(): void {
  scan(document);
  const observer = new MutationObserver((mutations) => {
    for (const mutation of mutations) {
      mutation.addedNodes.forEach((node) => {
        if (!(node instanceof HTMLElement)) return;
        if (node.classList.contains("liquid-loader")) enhance(node);
        scan(node);
      });
    }
  });
  if (document.body) observer.observe(document.body, { childList: true, subtree: true });
}

if (typeof document !== "undefined") {
  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", start);
  } else {
    start();
  }
}

export {};
