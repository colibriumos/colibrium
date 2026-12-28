// What the list says about the things the person copied. Nothing here
// touches the page, so it can be tried by itself.

/** How long ago, in as few letters as a row has room for. */
export function ago(time, now) {
  const minutes = Math.floor((now - time) / 60000);
  if (minutes < 1) return "now";
  if (minutes < 60) return `${minutes} min`;
  const hours = Math.floor(minutes / 60);
  return hours < 24 ? `${hours} h` : `${Math.floor(hours / 24)} d`;
}

/** What a row reads: the start of a text, or how large a picture is. */
export const label = clip => clip.kind === "picture" ? `Picture, ${clip.width} × ${clip.height}` : clip.text ?? "";

/** The desktop's icon for a row that has no picture of its own. */
export function icon(clip) {
  if (clip.kind === "picture") return "image";
  return /^https?:\/\/\S+$/.test(clip.text ?? "") ? "link" : "text";
}

/** The ones a search is for, in the order they came. Case is not looked at. */
export function found(clips, typed) {
  const wanted = typed.trim().toLowerCase();
  return wanted ? clips.filter(clip => label(clip).toLowerCase().includes(wanted)) : clips;
}

/** The row after a step up or down. Past the last comes the first. */
export const stepped = (at, step, rows) => rows ? (at + step + rows) % rows : 0;

/** Which row Ctrl and a key mean, or -1: the number keys 1 to 9 are the first nine rows. */
export const numbered = key => /^[1-9]$/.test(key) ? Number(key) - 1 : -1;
