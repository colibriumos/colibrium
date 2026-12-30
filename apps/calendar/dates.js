// Local noon avoids the missing or repeated hour at a daylight saving change.
export function day(date, offset = 0) {
  const result = new Date(date);
  result.setHours(12, 0, 0, 0);
  result.setDate(result.getDate() + offset);
  return result;
}

export function shift(date, months, preferred = date.getDate()) {
  const result = day(date);
  result.setMonth(result.getMonth() + months + 1, 0);
  result.setDate(Math.min(preferred, result.getDate()));
  return result;
}

// Include neighbours so a month with six rows never moves the controls.
export function page(date, first) {
  const start = day(date, 1 - date.getDate());
  const before = (start.getDay() - first + 7) % 7;
  return Array.from({ length: 42 }, (_, i) => day(start, i - before));
}

export function distance(from, to) {
  return Math.round((day(to) - day(from)) / 86400000);
}

// ISO weeks belong to the year of their Thursday. January 4 is in week one.
export function week(date) {
  const thursday = day(date, 3 - (date.getDay() + 6) % 7);
  const january = new Date(thursday);
  january.setMonth(0, 1);
  return 1 + Math.floor(distance(january, thursday) / 7);
}
