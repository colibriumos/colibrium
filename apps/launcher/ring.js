// The ring of programs round the half circle: which programs are on it,
// and where each one sits.

/** How many programs the ring has room for. */
export const ROOM = 13;

/**
 * The programs on the ring, by name, each with whether it runs now. They
 * are the ones the person put on the computer on purpose, and whatever
 * runs. A program that only came along with another is found by searching.
 * When there are more than fit, the ones that run stay and the rest are
 * taken from the start of the alphabet.
 */
export function ringed(installed, running, room = ROOM) {
  const runs = new Set(running.map(each => each.program).filter(Boolean));
  const byName = (a, b) => a.name.localeCompare(b.name);
  const programs = installed.filter(app => app.program && (app.chosen !== false || runs.has(app.app))).sort(byName);
  const kept = [...programs.filter(app => runs.has(app.app)), ...programs.filter(app => !runs.has(app.app))].slice(0, room);
  return kept.sort(byName).map(app => ({ app, runs: runs.has(app.app) }));
}

/** The starts of one program among everything that runs. */
export function starts(running, program) {
  return running.filter(each => each.program === program).map(each => each.start);
}

/**
 * Where `count` programs sit on the lower half of a circle, left to right,
 * as turns in degrees from the right-hand end of the circle's flat top. A
 * few sit close together at the bottom. Many spread out along the arc, and
 * never as high as the bar.
 */
export function turns(count) {
  if (count < 1) return [];
  const step = Math.min(19, 170 / Math.max(1, count - 1));
  const first = 90 + step * (count - 1) / 2;
  return Array.from({ length: count }, (_, at) => first - step * at);
}

/**
 * How large each of `count` programs is drawn, in rem, on a ring `far` rem
 * out: as large as `most`, and smaller when many sit close together.
 */
export function size(count, far, most) {
  if (count < 2) return most;
  const [first, next] = turns(count);
  return Math.min(most, (first - next) * Math.PI / 180 * far - .7);
}
