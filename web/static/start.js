// Einziges JavaScript: laedt das WebAssembly-Modul
import init from "/grafene_web.js";
// Vor dem Laden, sonst blitzt kurz die falsche Farbe auf
try {
  const theme = localStorage.getItem("theme");
  if (theme === "light" || theme === "dark") document.documentElement.dataset.theme = theme;
} catch {}
init();
