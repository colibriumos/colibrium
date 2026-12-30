// How JSON is coloured. The editor's own JSON comes with a checker that
// runs in a worker of its own. This is the colouring alone, and it takes
// the comments that many settings files have.

export const conf = {
  comments: { lineComment: "//", blockComment: ["/*", "*/"] },
  brackets: [["{", "}"], ["[", "]"]],
  autoClosingPairs: [
    { open: "{", close: "}", notIn: ["string"] },
    { open: "[", close: "]", notIn: ["string"] },
    { open: '"', close: '"', notIn: ["string"] },
  ],
  surroundingPairs: [{ open: "{", close: "}" }, { open: "[", close: "]" }, { open: '"', close: '"' }],
};

export const language = {
  defaultToken: "",
  tokenPostfix: ".json",
  brackets: [
    { open: "{", close: "}", token: "delimiter.bracket" },
    { open: "[", close: "]", token: "delimiter.array" },
  ],
  tokenizer: {
    root: [
      [/"(?:[^"\\]|\\.)*"(?=\s*:)/, "string.key"],
      [/"/, "string.value", "@string"],
      [/-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?/, "number"],
      [/\b(?:true|false|null)\b/, "keyword"],
      [/[{}\[\]]/, "@brackets"],
      [/[,:]/, "delimiter"],
      [/\/\/.*$/, "comment"],
      [/\/\*/, "comment", "@comment"],
      [/\s+/, ""],
    ],
    string: [
      [/[^\\"]+/, "string.value"],
      [/\\./, "string.escape"],
      [/"/, "string.value", "@pop"],
    ],
    comment: [
      [/[^/*]+/, "comment"],
      [/\*\//, "comment", "@pop"],
      [/[/*]/, "comment"],
    ],
  },
};

export const about = { id: "json", extensions: [".json", ".jsonc", ".json5"], aliases: ["JSON", "json"], mimetypes: ["application/json"] };
