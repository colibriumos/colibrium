// Finds what a person means from what each app says about itself: its
// name, the words its manifest lists, and its one line on what it is for.
// The launcher knows no app by name, so an app someone else wrote is found
// the same way as the desktop's own.

// How well one typed word fits one app. Lower is better, and 9 is no fit.
function fit(app, word) {
  const name = app.name.toLowerCase();
  if (name.startsWith(word)) return 0;
  if (name.split(/[\s-]+/).some(part => part.startsWith(word))) return 1;
  const words = (app.words ?? []).flatMap(said => [said, ...said.split(/[\s-]+/)]);
  if (words.some(said => said.startsWith(word))) return 2;
  if (name.includes(word)) return 3;
  const about = (app.about ?? "").toLowerCase().split(/[^\p{L}\p{N}]+/u);
  return about.some(part => part.startsWith(word)) ? 4 : 9;
}

// With nothing typed everything is listed, in two groups: what the person
// opens to work in, then the computer's settings. A group with nothing in
// it is left out.
export function grouped(apps) {
  const settings = app => app.kind === "settings";
  const groups = [["Apps", apps.filter(app => !settings(app))], ["Settings", apps.filter(settings)]];
  return groups.filter(([, inside]) => inside.length);
}

// The apps that fit everything typed, best first. An app fits as well as
// the word it fits worst. Apps that fit equally keep the order they came in.
export function found(apps, typed) {
  const words = typed.toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) return [...apps];
  const ranked = apps.map(app => [app, Math.max(...words.map(word => fit(app, word)))]);
  return ranked.filter(([, rank]) => rank < 9).sort((a, b) => a[1] - b[1]).map(([app]) => app);
}
