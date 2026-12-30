// The editor's colours, made from the desktop's look: the same ink,
// ground and accent as every other app, so a change of theme reaches the
// text too. Nothing here touches the page, so node can test it.

/**
 * A colour as a page computes it, as [red, green, blue, alpha], each from
 * 0 to 1. Null when it is written in a way this does not read.
 */
export function parse(text) {
  const parts = inside => inside.split(/[\s,/]+/).filter(Boolean).map(Number);
  let found = /^rgba?\(([^)]+)\)$/.exec(text.trim());
  if (found) {
    const [red, green, blue, alpha = 1] = parts(found[1]);
    return [red / 255, green / 255, blue / 255, alpha].some(Number.isNaN) ? null : [red / 255, green / 255, blue / 255, alpha];
  }
  found = /^color\(srgb ([^)]+)\)$/.exec(text.trim());
  if (found) {
    const [red, green, blue, alpha = 1] = parts(found[1]);
    return [red, green, blue, alpha].some(Number.isNaN) ? null : [red, green, blue, alpha];
  }
  return null;
}

const two = part => Math.round(Math.min(1, Math.max(0, part)) * 255).toString(16).padStart(2, "0");

/** A colour as the editor takes it, "#rrggbbaa". `seen` is how much of it shows, on top of its own. */
export const hex = ([red, green, blue, alpha = 1], seen = 1) => `#${two(red)}${two(green)}${two(blue)}${two(alpha * seen)}`;

/** How light a colour is to the eye, from 0 to 1. */
export function light([red, green, blue]) {
  const line = part => part <= 0.04045 ? part / 12.92 : ((part + 0.055) / 1.055) ** 2.4;
  return 0.2126 * line(red) + 0.7152 * line(green) + 0.0722 * line(blue);
}

/** One colour laid over another, both without their own alpha: `share` of the first. */
export const over = (top, under, share) => [0, 1, 2].map(at => top[at] * share + under[at] * (1 - share));

/**
 * The editor's theme from the look's colours: { ink, quiet, ground,
 * accent, good, warn, danger, glint }, each as `parse` gives it.
 *
 * The text has no ground of its own: the tile's shows through. What
 * floats over the text (find, the menu, the list of commands) stands on
 * the look's ground, nearly solid, so that it reads over any text.
 */
export function theme({ ink, quiet, ground, accent, good, warn, danger, glint }) {
  const dark = light(ink) > light(ground);
  // A word's colour is taken without how much of it shows, so a quieter
  // word is the ink mixed towards the ground.
  const word = colour => hex(colour).slice(1, 7);
  const faint = share => word(over(ink, ground, share));
  const none = "#00000000";
  const floats = hex([...over(ink, ground, 0.05), 1], 0.97);
  const field = hex([...over(ink, ground, 0.1), 1]);
  const picked = hex(accent, 0.24);
  return {
    base: dark ? "vs-dark" : "vs",
    // Nothing is taken from the editor's own themes: every colour of a word is one of the look's.
    inherit: false,
    rules: [
      { token: "", foreground: word(ink) },
      { token: "comment", foreground: faint(0.48) },
      { token: "keyword", foreground: word(accent) },
      { token: "tag", foreground: word(accent) },
      { token: "metatag", foreground: word(accent) },
      { token: "string", foreground: word(good) },
      { token: "string.key", foreground: word(glint) },
      { token: "string.escape", foreground: word(warn) },
      { token: "regexp", foreground: word(warn) },
      { token: "number", foreground: word(warn) },
      { token: "constant", foreground: word(warn) },
      { token: "type", foreground: word(glint) },
      { token: "namespace", foreground: word(glint) },
      { token: "attribute.name", foreground: word(glint) },
      { token: "attribute.value", foreground: word(good) },
      { token: "variable", foreground: word(ink) },
      { token: "variable.predefined", foreground: word(glint) },
      { token: "identifier", foreground: word(ink) },
      { token: "delimiter", foreground: faint(0.72) },
      { token: "operator", foreground: faint(0.72) },
      { token: "annotation", foreground: word(glint) },
      { token: "emphasis", fontStyle: "italic" },
      { token: "strong", fontStyle: "bold" },
      { token: "invalid", foreground: word(danger) },
    ],
    colors: {
      "editor.background": none,
      "editor.foreground": hex(ink),
      "editorGutter.background": none,
      "editorLineNumber.foreground": hex(quiet, 0.5),
      "editorLineNumber.activeForeground": hex(ink),
      "editorCursor.foreground": hex(accent),
      "editor.lineHighlightBackground": hex(ink, 0.045),
      "editor.lineHighlightBorder": none,
      "editor.selectionBackground": hex(accent, 0.3),
      "editor.inactiveSelectionBackground": hex(accent, 0.16),
      "editor.selectionHighlightBackground": hex(ink, 0.1),
      "editor.wordHighlightBackground": hex(ink, 0.08),
      "editor.findMatchBackground": hex(warn, 0.5),
      "editor.findMatchHighlightBackground": hex(warn, 0.22),
      "editor.findRangeHighlightBackground": hex(ink, 0.06),
      "editorBracketMatch.background": hex(accent, 0.2),
      "editorBracketMatch.border": none,
      ...Object.fromEntries([1, 2, 3, 4, 5, 6].map(depth => [`editorBracketHighlight.foreground${depth}`, hex(over(ink, ground, 0.72))])),
      "editorBracketHighlight.unexpectedBracket.foreground": hex(danger),
      "editorIndentGuide.background1": hex(ink, 0.08),
      "editorIndentGuide.activeBackground1": hex(ink, 0.22),
      "editorWhitespace.foreground": hex(ink, 0.18),
      "editorLink.activeForeground": hex(accent),
      "editorOverviewRuler.border": none,
      "editorOverviewRuler.background": none,
      "scrollbar.shadow": none,
      "scrollbarSlider.background": hex(ink, 0.16),
      "scrollbarSlider.hoverBackground": hex(ink, 0.26),
      "scrollbarSlider.activeBackground": hex(ink, 0.36),
      "focusBorder": hex(accent),
      "foreground": hex(ink),
      "descriptionForeground": hex(quiet),
      "icon.foreground": hex(quiet),
      "widget.shadow": "#00000066",
      "widget.border": hex(ink, 0.12),
      "editorWidget.background": floats,
      "editorWidget.foreground": hex(ink),
      "editorWidget.border": hex(ink, 0.12),
      "editorHoverWidget.background": floats,
      "editorHoverWidget.border": hex(ink, 0.12),
      "editorSuggestWidget.background": floats,
      "editorSuggestWidget.border": hex(ink, 0.12),
      "editorSuggestWidget.foreground": hex(ink),
      "editorSuggestWidget.selectedBackground": picked,
      "editorSuggestWidget.highlightForeground": hex(accent),
      "editorSuggestWidget.focusHighlightForeground": hex(accent),
      "input.background": field,
      "input.foreground": hex(ink),
      "input.border": hex(ink, 0.12),
      "input.placeholderForeground": hex(quiet, 0.7),
      "inputOption.activeBackground": picked,
      "inputOption.activeBorder": hex(accent),
      "inputOption.activeForeground": hex(ink),
      "inputOption.hoverBackground": hex(ink, 0.1),
      "toolbar.hoverBackground": hex(ink, 0.1),
      "menu.background": floats,
      "menu.foreground": hex(ink),
      "menu.selectionBackground": picked,
      "menu.selectionForeground": hex(ink),
      "menu.separatorBackground": hex(ink, 0.1),
      "menu.border": hex(ink, 0.12),
      "quickInput.background": floats,
      "quickInput.foreground": hex(ink),
      "quickInputTitle.background": none,
      "quickInputList.focusBackground": picked,
      "quickInputList.focusForeground": hex(ink),
      "pickerGroup.foreground": hex(accent),
      "pickerGroup.border": hex(ink, 0.1),
      "list.hoverBackground": hex(ink, 0.06),
      "list.focusBackground": picked,
      "list.activeSelectionBackground": picked,
      "list.activeSelectionForeground": hex(ink),
      "list.highlightForeground": hex(accent),
      "list.focusHighlightForeground": hex(accent),
      "keybindingLabel.background": hex(ink, 0.08),
      "keybindingLabel.foreground": hex(ink),
      "keybindingLabel.border": hex(ink, 0.14),
      "keybindingLabel.bottomBorder": hex(ink, 0.2),
      "editorError.foreground": hex(danger),
      "editorWarning.foreground": hex(warn),
      "editorUnicodeHighlight.border": hex(warn),
    },
  };
}
