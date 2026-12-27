// The buttons beside the headline choose which picture of the app is shown.
{
  const buttons = [...document.querySelectorAll(".chips [data-open]")], app = document.getElementById("app");
  const views = [...app.querySelectorAll("[data-view]")];
  for (const b of buttons) b.addEventListener("click", () => {
    for (const x of buttons) x.setAttribute("aria-pressed", x === b);
    for (const v of views) v.hidden = v.dataset.view !== b.dataset.open;
    if (app.getBoundingClientRect().top > innerHeight * 0.7) app.scrollIntoView({ behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth", block: "center" });
  });
  // Get the other pictures once the page has loaded, so that a click shows them at once.
  addEventListener("load", () => setTimeout(() => views.forEach(v => { v.firstChild.loading = "eager"; }), 300));
}
