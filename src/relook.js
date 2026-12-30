// Keep the loaded sheet until its replacement succeeds. A newer request
// supersedes any in flight, even if their load events arrive out of order.
for (const link of document.querySelectorAll('link[rel~="stylesheet"]')) {
  if (new URL(link.href, location.href).pathname !== "/desktop.css" || link.hasAttribute("data-pending")) continue;
  const next = link.cloneNode();
  link.pendingSheet?.remove();
  link.pendingSheet = next;
  next.dataset.pending = "";
  next.href = "/desktop.css?" + Date.now();
  next.addEventListener("load", () => {
    if (link.pendingSheet !== next) return;
    delete next.dataset.pending;
    link.remove();
  }, { once: true });
  next.addEventListener("error", () => {
    if (link.pendingSheet === next) delete link.pendingSheet;
    next.remove();
  }, { once: true });
  link.after(next);
}
