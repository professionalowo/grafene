// Kein Modul: laeuft vor dem ersten Bild, sonst blitzt kurz die falsche Farbe auf
try {
  const theme = localStorage.getItem("theme");
  if (theme === "light" || theme === "dark") document.documentElement.dataset.theme = theme;
} catch {}
