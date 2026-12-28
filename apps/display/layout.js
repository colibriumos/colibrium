// Where monitors sit beside each other, in the pixels apps count in.

/** A monitor as a box: { name, x, y, w, h }. A scaled monitor is smaller, a turned one is on its side. */
export function shape({ name, x, y, width, height, scale, turned = 0 }) {
  const [w, h] = turned % 2 ? [height, width] : [width, height];
  return { name, x, y, w: Math.round(w / scale), h: Math.round(h / scale) };
}

const overlap = (a, b) => a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;

/** The box that holds every box: { x, y, w, h }. */
export function around(boxes) {
  const [x, y] = [Math.min(...boxes.map(box => box.x)), Math.min(...boxes.map(box => box.y))];
  return { x, y, w: Math.max(...boxes.map(box => box.x + box.w)) - x, h: Math.max(...boxes.map(box => box.y + box.h)) - y };
}

/** Where `moved` goes to sit on one side of `other`, tops or left edges in line: { x, y }. */
export function beside(moved, other, side) {
  return {
    left: { x: other.x - moved.w, y: other.y },
    right: { x: other.x + other.w, y: other.y },
    above: { x: other.x, y: other.y - moved.h },
    below: { x: other.x, y: other.y + other.h },
  }[side];
}

/**
 * Where a monitor let go at its x and y comes to rest: against the nearest
 * edge of another, never on top of one. Along that edge it stays where it
 * was let go, unless an end or the middle is near, which it then takes.
 * Null with no other monitor to rest against.
 */
export function dropped(moved, others, near = 0.06) {
  let best = null;
  for (const other of others) {
    const along = (at, size, from, length) => {
      const place = Math.min(Math.max(at, from - size + 1), from + length - 1);
      const stops = [from, from + length - size, from + (length - size) / 2];
      const stop = stops.reduce((best, each) => Math.abs(place - each) < Math.abs(place - best) ? each : best);
      return Math.round(Math.abs(place - stop) <= near * length ? stop : place);
    };
    const [down, across] = [along(moved.y, moved.h, other.y, other.h), along(moved.x, moved.w, other.x, other.w)];
    const spots = [
      { x: other.x - moved.w, y: down }, { x: other.x + other.w, y: down },
      { x: across, y: other.y - moved.h }, { x: across, y: other.y + other.h },
    ];
    for (const spot of spots) {
      if (others.some(each => overlap({ ...moved, ...spot }, each))) continue;
      const far = Math.hypot(spot.x - moved.x, spot.y - moved.y);
      if (!best || far < best.far) best = { ...spot, far };
    }
  }
  return best && { x: best.x, y: best.y };
}
