// What the Running pages say, apart from drawing it.

/** How much memory, as the bar writes it. */
export function held(bytes) {
  if (!(bytes > 0)) return "";
  const mib = bytes / 2 ** 20;
  return mib < 1000 ? `${Math.max(1, Math.round(mib))} MiB` : `${(mib / 1024).toFixed(1)} GiB`;
}

/** The line under a program's name: what it holds. Its group says whether it shows a window. */
export function detail({ memory }) {
  return held(memory);
}

/** The programs in the background, and the rest. */
export function split(list) {
  return { hidden: list.filter(each => each.background), shown: list.filter(each => !each.background) };
}

/**
 * What the menu of a program's item offers. A program that was removed
 * since it started can only be closed.
 */
export function choices({ program }) {
  const quit = { value: "quit", label: "Quit" };
  return program ? [{ value: "open", label: "Open" }, quit] : [quit];
}
