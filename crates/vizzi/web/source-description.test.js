import test from "node:test";
import assert from "node:assert/strict";
import { describeSource } from "./source-description.js";

const source = (reason, language = null, extension = "h") => ({ encoding: "utf8", classification: { kind: "source_only", reason, language, provenance: { kind: "extension", extension } }, outlines: [] });
test("source-only reasons, assignment evidence, and encoding stay distinct", () => {
  assert.equal(describeSource(null).coverage, "No source selected");
  assert.deepEqual(describeSource(null).diagnostics, []);
  for (const [reason, language, extension, name, message] of [
    ["language_unassigned", null, "h", "C/C++", "language is unassigned"],
    ["dialect_unsupported", "cuda", "cuh", "CUDA", "CUDA analysis"],
    ["fragment_unassigned", null, "inl", "C/C++", "fragment"],
    ["analyzer_unavailable", "cpp", "cpp", "C++", "C++ analyzer is unavailable"],
  ]) {
    const description = describeSource(source(reason, language, extension));
    assert.equal(description.coverage, `${name}: source only · by .${extension} extension`);
    assert.ok(description.diagnostics.some(text => text.includes(message)));
  }
  const input = source("language_unassigned"); input.encoding = "unsupported";
  const description = describeSource(input);
  assert.equal(description.diagnostics.length, 2);
  assert.ok(description.diagnostics[0].includes("language is unassigned"));
  assert.ok(description.diagnostics[1].includes("UTF-8"));
  input.classification.provenance = { kind: "explicit_scope", scope: "include" };
  assert.equal(describeSource(input).coverage, "C/C++: source only · assigned for include");
});
test("source-only documents and project files show their format or project type", () => {
  const readmeWithoutPath = source("documentation");
  readmeWithoutPath.classification.provenance = { kind: "explicit_scope", scope: "README" };
  assert.deepEqual(describeSource(readmeWithoutPath), { coverage: "Plain text: source only · README", diagnostics: [] });
  for (const [path, name] of [
    ["README", "Plain text"], ["notes/README.MD", "Markdown"], ["README.markdown", "Markdown"],
    ["README.rst", "reStructuredText"], ["README.adoc", "AsciiDoc"], ["README.txt", "Plain text"],
  ]) {
    const input = source("documentation");
    input.path = path;
    input.classification.provenance = { kind: "explicit_scope", scope: path };
    assert.deepEqual(describeSource(input), { coverage: `${name}: source only · README`, diagnostics: [] });
  }
  for (const [language, extension, name] of [["json", "json", "JSON"], ["toml", "toml", "TOML"], ["markdown", "md", "Markdown"]]) {
    assert.equal(describeSource(source("analysis_not_requested", language, extension)).coverage, `${name}: source only · by .${extension} extension`);
  }
  for (const [language, path, name] of [
    ["cargo", "Cargo.toml", "Rust project"], ["python-project", "pyproject.toml", "Python project"],
    ["ruby-project", "Gemfile.lock", "Ruby project"], ["java-project", "pom.xml", "Java project"],
    ["csharp-project", "Example.csproj", "C# project"], ["javascript-project", "tsconfig.json", "JavaScript/TypeScript project"],
  ]) {
    const input = source("project_metadata", language);
    input.classification.provenance = { kind: "explicit_scope", scope: path };
    assert.equal(describeSource(input).coverage, `${name}: source only · assigned for ${path}`);
  }
  assert.equal(describeSource(source("outside_analysis_scope")).coverage, "Unknown language: source only · by .h extension");
});
test("analysis status shows the parse result and language assignment", () => {
  for (const [coverage, label] of [["syntax", "syntax parsed"], ["partial", "partial syntax"], ["unavailable", "analysis unavailable"]]) {
    const input = { encoding: "utf8", classification: { kind: "assigned", language: "rust", provenance: { kind: "extension", extension: "rs" } }, outlines: [{ context: { language: "rust" }, coverage, diagnostics: ["existing diagnostic"] }] };
    const description = describeSource(input);
    assert.equal(description.coverage, `Rust: ${label} · by .rs extension`);
    assert.deepEqual(description.diagnostics, ["existing diagnostic"]);
    assert.deepEqual(input.outlines[0].diagnostics, ["existing diagnostic"]);
    input.encoding = "unsupported"; input.outlines[0].diagnostics = ["Source is not UTF-8"];
    assert.deepEqual(describeSource(input).diagnostics, ["Source is not UTF-8"]);
    input.outlines[0].diagnostics = ["Existing warning", "Source is not UTF-8"];
    assert.deepEqual(describeSource(input).diagnostics, ["Existing warning", "Source is not UTF-8"]);
  }
  const combined = { encoding: "utf8", classification: { kind: "assigned", language: "rust", provenance: { kind: "extension", extension: "rs" } }, outlines: [
    { context: { language: "rust" }, coverage: "syntax", diagnostics: [] },
    { context: { language: "python" }, coverage: "partial", diagnostics: [] },
  ] };
  assert.equal(describeSource(combined).coverage, "Rust: syntax parsed · Python: partial syntax · by .rs extension");
  assert.equal(describeSource({ ...combined, outlines: [] }).coverage, "Rust: analysis unavailable · by .rs extension");
});
test("analyzed files use the proper names of their languages and dialects", () => {
  for (const [language, extension, name] of [
    ["c", "c", "C"], ["cpp", "cpp", "C++"], ["csharp", "cs", "C#"], ["java", "java", "Java"],
    ["javascript", "jsx", "JavaScript"], ["ruby", "rb", "Ruby"], ["typescript", "ts", "TypeScript"],
    ["tsx", "tsx", "TSX"], ["elixir", "ex", "Elixir"],
  ]) {
    const input = {
      encoding: "utf8",
      classification: { kind: "assigned", language, provenance: { kind: "extension", extension } },
      outlines: [{ context: { language }, coverage: "syntax", diagnostics: [] }],
    };
    assert.equal(describeSource(input).coverage, `${name}: syntax parsed · by .${extension} extension`);
  }
});
test("deferred analysis preserves language assignment and its resource explanation", () => {
  const input = { encoding:"utf8", classification:{kind:"assigned",language:"cpp",provenance:{kind:"explicit_scope",scope:"."}},
    outlines:[{context:{language:"cpp"},coverage:"deferred",diagnostics:["Analysis deferred: active input capacity is occupied; source remains available"]}] };
  const description = describeSource(input);
  assert.equal(description.coverage, "C++: analysis deferred · assigned for .");
  assert.deepEqual(description.diagnostics, input.outlines[0].diagnostics);
});
