// Start-up sign switched off (Settings > General): hidden before the page is painted.
// The key is written by src/splash.ts.
if (localStorage.getItem("rustremote.splash.shown") === "0") document.documentElement.classList.add("no-splash");
