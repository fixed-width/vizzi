import { mapFileTypes } from "./appearance.js";

const languageNames = {
  ...mapFileTypes,
  markdown: "Markdown",
  tsx: "TSX",
  cargo: "Rust project",
  "python-project": "Python project",
  "ruby-project": "Ruby project",
  "go-project": "Go project",
  "java-project": "Java project",
  "csharp-project": "C# project",
  "javascript-project": "JavaScript/TypeScript project",
};

const readmeFormats = new Map([
  ["md", "Markdown"],
  ["markdown", "Markdown"],
  ["rst", "reStructuredText"],
  ["adoc", "AsciiDoc"],
]);

export function languageName(language) {
  return Object.hasOwn(languageNames, language)
    ? languageNames[language]
    : language.charAt(0).toUpperCase() + language.slice(1);
}

function sourceOnlyLanguage({ language, reason }, path) {
  if (language) return languageName(language);
  if (reason === "documentation") {
    const extension = path?.split(".").at(-1).toLowerCase();
    return readmeFormats.get(extension) ?? "Plain text";
  }
  if (reason === "language_unassigned" || reason === "fragment_unassigned") return "C/C++";
  return "Unknown language";
}

export function describeSource(source) {
  if (!source) return { coverage: "No source selected", diagnostics: [] };
  const { classification, outlines, encoding } = source;
  const diagnostics = outlines.flatMap(outline => outline.diagnostics);
  const provenance = classification.provenance;
  const evidence = provenance.kind === "extension" ? `by .${provenance.extension} extension` : `assigned for ${provenance.scope}`;
  let coverage;
  if (classification.kind === "source_only") {
    const name = sourceOnlyLanguage(classification, source.path);
    const detail = classification.reason === "documentation" ? "README" : evidence;
    coverage = `${name}: source only · ${detail}`;
    const explanations = {
      language_unassigned: "C/C++ language is unassigned; source is available without an outline",
      dialect_unsupported: "CUDA analysis is unavailable; source remains readable",
      fragment_unassigned: "Textual fragment has no language assignment",
      analyzer_unavailable: `${name} analyzer is unavailable; source remains readable`,
    };
    const explanation = explanations[classification.reason];
    if (explanation) diagnostics.push(explanation);
  } else {
    const statuses = outlines.map(outline => `${languageName(outline.context.language)}: ${outline.coverage === "syntax" ? "syntax parsed" : outline.coverage === "partial" ? "partial syntax" : outline.coverage === "deferred" ? "analysis deferred" : "analysis unavailable"}`);
    if (!statuses.length) statuses.push(`${languageName(classification.language)}: analysis unavailable`);
    coverage = [...statuses, evidence].join(" · ");
  }
  if (encoding === "unsupported" && !diagnostics.some(text => text.includes("UTF-8"))) diagnostics.push("Source is not UTF-8; text preview is unavailable");
  return { coverage, diagnostics };
}
