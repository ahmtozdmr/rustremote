{
  // Tabs: click, or arrow keys as in any tab strip.
  for (const box of document.querySelectorAll("[data-tabs]")) {
    const tabs = [...box.querySelectorAll("[role=tab]")];
    const pick = tab => {
      for (const t of tabs) {
        const on = t === tab;
        t.setAttribute("aria-selected", on);
        t.tabIndex = on ? 0 : -1;
        document.getElementById(t.getAttribute("aria-controls")).hidden = !on;
      }
    };
    tabs.forEach((t, i) => {
      t.addEventListener("click", () => pick(t));
      t.addEventListener("keydown", e => {
        const to = { ArrowRight: i + 1, ArrowDown: i + 1, ArrowLeft: i - 1, ArrowUp: i - 1, Home: 0, End: tabs.length - 1 }[e.key];
        if (to === undefined) return;
        e.preventDefault();
        const next = tabs[(to + tabs.length) % tabs.length];
        pick(next); next.focus();
      });
    });
  }

  // The cord switches the sign. Sound only after a pull, never by itself.
  const hero = document.querySelector(".hero"), cord = document.querySelector(".cord");
  let sound;
  cord.addEventListener("click", () => {
    const on = hero.dataset.lit !== "true";
    hero.dataset.lit = on;
    cord.setAttribute("aria-label", on ? cord.dataset.off : cord.dataset.on);
    cord.classList.remove("pulled"); void cord.offsetWidth; cord.classList.add("pulled");
    if (sound) sound.pause();
    if (on) {
      sound ??= new Audio(cord.dataset.sound);
      sound.volume = 0.35; sound.currentTime = 0;
      sound.play().catch(() => {});
    }
  });
}
