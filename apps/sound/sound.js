// What the sign, the item in the bar and the popup all say about a level.
/** How many steps the scale has. A press of a volume key moves it by one. */
export const STEPS = 20;
export const percent = volume => Math.round(volume * 100);
/** The level in a few characters, for the bar. `sound` is null with no output. */
export const short = sound => !sound ? "No output" : sound.muted ? "Muted" : `${percent(sound.volume)}%`;
