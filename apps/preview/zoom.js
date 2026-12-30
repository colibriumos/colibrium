// The sizes a picture or a page is shown at, and the short form of a long
// name. Nothing here touches the page, so node can test it.

/** The sizes the zoom buttons step through. 1 is the thing's own size. */
export const STEPS = [0.1, 0.25, 0.33, 0.5, 0.67, 0.75, 1, 1.25, 1.5, 2, 3, 4, 6, 8];

/** The next size up (way 1) or down (way -1) from any size, also one between two steps. */
export function step(now, way) {
  // A step that would change next to nothing is passed over: from 68% the next one down is 50%, not 67%.
  const near = 1.03;
  if (way > 0) return STEPS.find(size => size > now * near) ?? STEPS.at(-1);
  return STEPS.findLast(size => size < now / near) ?? STEPS[0];
}

/** A size turned by a wheel or a pinch, kept between the smallest and the largest step. */
export function turned(now, by) {
  return Math.min(STEPS.at(-1), Math.max(STEPS[0], now * by));
}

/**
 * The size at which a thing of this width and height fits the room, and
 * never larger than `most`: a small picture is not blown up to fill a tile.
 */
export function fit(width, height, room, most = 1) {
  if (!(width > 0 && height > 0 && room.width > 0 && room.height > 0)) return most;
  return Math.min(most, room.width / width, room.height / height);
}

/** A size as the person reads it: 0.67 is "67%". */
export const percent = size => `${Math.round(size * 100)}%`;

/** A long name with its middle left out, so that its ending still shows. */
export function short(name, most = 44) {
  const letters = [...name];
  if (letters.length <= most) return name;
  const tail = Math.min(12, Math.floor(most / 3));
  return `${letters.slice(0, most - tail - 1).join("")}…${letters.slice(-tail).join("")}`;
}

/** The page whose part of the column holds this place: tops are where each page begins, in order. */
export function under(tops, place) {
  let low = 0, high = tops.length - 1;
  while (low < high) {
    const middle = (low + high + 1) >> 1;
    if (tops[middle] <= place) low = middle; else high = middle - 1;
  }
  return low;
}

/** Prefer the end pages at the scroll limits, even on a tall, narrow tile. */
export function readingPage(tops, top, height, total) {
  if (top <= 0) return 1;
  if (top + height >= total - 1) return tops.length;
  return under(tops, top + height / 2) + 1;
}
