//! C# source selection, declarations, and call navigation through the built-in registry.

use std::sync::Arc;
use vizzi_core::{
    analysis::{Analyzer, Languages},
    capture::CapturePlan,
    coloring::Style,
    model::{ContextId, Coverage, Document, EntityId, WorkspaceId},
    policy::PolicyConfig,
    structure::Structure,
};

fn parser() -> Box<dyn Analyzer> {
    Languages::builtin()
        .unwrap()
        .select("csharp")
        .expect("C# adapter is registered")
        .create()
        .unwrap()
}

#[test]
fn outlines_file_scoped_namespace_and_named_members() {
    let source = r#"namespace Demo.Tools;
public record Packet(int Value);
public struct Marker {}
public enum Mode { Active }
public delegate int Read();
public interface ICounter { int Next(); }
public class Counter {
    public const int Default = 1;
    int first, second;
    public int Value { get; }
    public Counter() {}
    public int Next() => Increment();
    public int Next(int step) {
        int Increment() => step;
        return Increment();
    }
    public event System.Action? Changed;
    public event System.Action Other { add {} remove {} }
}
"#;
    let analysis = parser().analyze(source.as_bytes()).unwrap();
    assert_eq!(analysis.coverage, Coverage::Syntax, "{analysis:?}");
    let outline = analysis
        .facts
        .iter()
        .map(|fact| {
            assert_eq!(&source[fact.name_span.clone().unwrap()], fact.name);
            (
                fact.kind.as_str(),
                fact.name.as_str(),
                fact.parent.map(|index| analysis.facts[index].name.as_str()),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        outline,
        [
            ("namespace", "Demo.Tools", None),
            ("record", "Packet", Some("Demo.Tools")),
            ("struct", "Marker", Some("Demo.Tools")),
            ("enum", "Mode", Some("Demo.Tools")),
            ("enum_member", "Active", Some("Mode")),
            ("delegate", "Read", Some("Demo.Tools")),
            ("interface", "ICounter", Some("Demo.Tools")),
            ("signature", "Next", Some("ICounter")),
            ("class", "Counter", Some("Demo.Tools")),
            ("constant", "Default", Some("Counter")),
            ("field", "first", Some("Counter")),
            ("field", "second", Some("Counter")),
            ("property", "Value", Some("Counter")),
            ("function", "Counter", Some("Counter")),
            ("function", "Next", Some("Counter")),
            ("function", "Next", Some("Counter")),
            ("function", "Increment", Some("Next")),
            ("event", "Changed", Some("Counter")),
            ("event", "Other", Some("Counter")),
        ]
    );
    let [expression_body, block_body] = &analysis.facts[14..16] else {
        unreachable!();
    };
    assert_ne!(expression_body.key, block_body.key);
    assert_eq!(
        &source[expression_body.declaration_span.clone().unwrap()],
        "public int Next() => Increment();"
    );
    assert_eq!(analysis.facts[0].span, 0..source.len());
    let coloring = analysis.coloring.unwrap();
    let styles = coloring.spans(0..source.len(), 256).unwrap();
    for (token, kind) in [
        ("namespace", Style::Keyword),
        ("Packet", Style::Type),
        ("1", Style::Number),
    ] {
        assert!(
            styles
                .iter()
                .any(|span| { span.kind == kind && source[span.start..span.end].contains(token) }),
            "{token}"
        );
    }
}

#[test]
fn conditional_file_scoped_namespaces_preserve_keys_and_stay_in_their_branch() {
    let before = "namespace Demo;\nclass Caller { void Run() {} }\n";
    let guarded = format!(
        "#if FEATURE\n{before}#if NESTED\nclass Nested {{}}\n#endif\n\
         #elif OTHER\nnamespace Alternative;\nclass Peer {{}}\n\
         #else\nclass Fallback {{}}\n#endif\nclass Outside {{}}\n\
         #if FINAL\nclass Default {{}}\n#else\nnamespace Last;\nclass End {{}}\n#endif\n"
    );
    let mut parser = parser();
    let before = parser.analyze(before.as_bytes()).unwrap();
    let after = parser.analyze(guarded.as_bytes()).unwrap();
    assert_eq!(after.coverage, Coverage::Syntax);
    let fact = |name| after.facts.iter().find(|fact| fact.name == name).unwrap();
    let parent = |name| {
        fact(name)
            .parent
            .map(|index| after.facts[index].name.as_str())
    };
    assert_eq!(parent("Caller"), Some("Demo"));
    assert_eq!(parent("Nested"), Some("Demo"));
    assert_eq!(parent("Peer"), Some("Alternative"));
    assert_eq!(parent("Fallback"), None);
    assert_eq!(parent("Outside"), None);
    assert_eq!(parent("Default"), None);
    assert_eq!(parent("End"), Some("Last"));
    assert_eq!(fact("Run").key, before.facts[2].key);
    assert!(fact("Run").unique);
    assert_eq!(fact("Demo").span.end, guarded.find("#elif").unwrap());
    assert_eq!(fact("Alternative").span.end, guarded.find("#else").unwrap());
}

#[test]
fn written_calls_keep_exact_terminal_names_and_lexical_owners() {
    let source = r#"namespace Demo {
    class Caller {
        void Run() {
            int Local() => Helper();
            /* 😀 */ peer?.Send<int>(Local());
            _ = new global::Other.Box<string>();
            _ = new();
            callbacks[0]();
            var value = "Ignored()";
        }
    }
}
"#;
    let analysis = parser().analyze(source.as_bytes()).unwrap();
    assert_eq!(analysis.coverage, Coverage::Syntax);
    assert_eq!(analysis.facts[1].parent, Some(0));
    let calls = analysis.calls.unwrap();
    assert_eq!(calls.omitted, 0);
    let actual = calls
        .sites
        .iter()
        .map(|site| {
            assert_eq!(&source[site.span.clone()], site.spelling);
            assert_eq!(
                site.name_span.as_ref().map(|span| &source[span.clone()]),
                site.name.as_deref()
            );
            assert!(site.target.is_none());
            (
                site.spelling.as_str(),
                site.name.as_deref(),
                analysis.facts[site.owner.unwrap()].name.as_str(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        actual,
        [
            ("Helper", Some("Helper"), "Local"),
            ("peer?.Send<int>", Some("Send"), "Run"),
            ("Local", Some("Local"), "Run"),
            ("global::Other.Box<string>", Some("Box"), "Run"),
            ("new", Some("new"), "Run"),
            ("callbacks[0]", None, "Run"),
        ]
    );
}

#[test]
fn null_suppressed_calls_keep_the_written_spelling_and_identifier() {
    let source = "class Caller { void Run(System.Action? handler, int counter) { \
        handler!(); ((handler!)!)(); (counter++)(); } }";
    let analysis = parser().analyze(source.as_bytes()).unwrap();
    assert_eq!(analysis.coverage, Coverage::Syntax);
    let calls = analysis.calls.unwrap();
    let spellings_and_names = calls
        .sites
        .iter()
        .map(|site| {
            assert_eq!(
                site.name_span.as_ref().map(|span| &source[span.clone()]),
                site.name.as_deref()
            );
            (site.spelling.as_str(), site.name.as_deref())
        })
        .collect::<Vec<_>>();
    assert_eq!(
        spellings_and_names,
        [
            ("handler!", Some("handler")),
            ("((handler!)!)", Some("handler")),
            ("(counter++)", None),
            ("++", Some("++")),
        ]
    );
}

#[test]
fn call_navigation_captures_csharp_and_preserves_cross_file_overload_candidates() {
    let workspace = WorkspaceId::derive(&[b"csharp"]);
    let languages = Languages::builtin().unwrap();
    assert!(
        languages
            .call_languages()
            .iter()
            .any(|name| name == "csharp")
    );
    let plan = CapturePlan::new(
        PolicyConfig {
            exclusions: vec!["obj".into()],
            ..Default::default()
        },
        &languages,
    )
    .unwrap();
    assert_eq!(plan.policy().classify("obj/Generated.cs").unwrap(), None);
    assert_eq!(plan.policy().classify("Library.dll").unwrap(), None);
    let mut parser = parser();
    let docs = [
        ("Caller.cs", "namespace Demo; class Caller { void Run() => Library.Read(7); }"),
        ("Library.cs", "namespace Demo; class Library { static int Read(int n) => n; static int Read(string n) => n.Length; }"),
    ]
    .map(|(path, source)| {
        let classification = plan.policy().classify(path).unwrap().unwrap();
        assert_eq!(classification.assigned_language(), Some("csharp"));
        Arc::new(
            Document::capture(
                workspace.clone(),
                path.into(),
                source.as_bytes(),
                vec![parser.analyze(source.as_bytes()).unwrap()],
                classification,
            )
            .unwrap(),
        )
    });
    let snapshot = plan.snapshot(workspace, docs.into()).unwrap();
    let index = Structure::new(&snapshot);
    let caller = &index.functions("Caller.cs", "Run", 0).unwrap().items[0].symbol;
    let outgoing = index.outgoing(&caller.id, "Caller.cs", 0).unwrap();
    let [call] = outgoing.items.as_slice() else {
        panic!("expected a single written call");
    };
    assert_eq!(call.binding, None);
    assert_eq!(call.name.as_deref(), Some("Read"));
    assert_eq!(call.candidates.len(), 2);
    assert!(
        call.candidates
            .iter()
            .all(|candidate| candidate.source.path == "Library.cs")
    );
    assert_ne!(call.candidates[0].id, call.candidates[1].id);
}

#[test]
fn csharp_overload_keys_follow_signatures_across_reordering_and_parameter_renames() {
    let mut parser = parser();
    let first = parser
        .analyze(
            br#"class Counter {
        static int Count(int value = 1) => value;
        static int Count(string value) => value.Length;
        static T Count<T>(T value) => value;
        static int Count(ref int value) => value;
    }"#,
        )
        .unwrap();
    let updated = parser
        .analyze(
            br#"class Counter {
        static int Count(out int other) { other = 2; return other; }
        static U Count<U>(U other) => other;
        static int Count(string /* note */ other) => 7;
        static int Count(int other = 9) => other;
    }"#,
        )
        .unwrap();
    let original = &first.facts[1..];
    let reordered = &updated.facts[1..];
    assert_eq!(original.len(), 4);
    assert!(
        original
            .iter()
            .chain(reordered)
            .all(|fact| fact.name == "Count" && fact.unique)
    );
    assert_eq!(
        original.iter().map(|fact| &fact.key).collect::<Vec<_>>(),
        reordered
            .iter()
            .rev()
            .map(|fact| &fact.key)
            .collect::<Vec<_>>()
    );
    let duplicate = parser
        .analyze(b"class C { void Read(ref int n) {} void Read(out int m) {} }")
        .unwrap();
    assert!(duplicate.facts[1..].iter().all(|fact| !fact.unique));
    let generic = parser
        .analyze(b"class C<T> { void Read(T n) {} void Read(string s) {} }")
        .unwrap();
    let renamed = parser
        .analyze(b"class C<U> { void Read(U val) {} void Read(string val) {} }")
        .unwrap();
    assert_eq!(generic.facts[1].key, renamed.facts[1].key);
    assert_eq!(generic.facts[2].key, renamed.facts[2].key);
}

#[test]
fn csharp_extension_overloads_keep_the_receiver_type_in_their_identity() {
    let mut parser = parser();
    let first = parser
        .analyze(
            br#"static class Extensions {
        extension(string receiver) { public int Read() => 1; }
        extension(int receiver) { public int Read() => 2; }
        extension<T>(System.Collections.Generic.List<T> items) { public T Find(T value) => value; }
    }"#,
        )
        .unwrap();
    let reordered = parser
        .analyze(
            br#"static class Extensions {
        extension<U>(System.Collections.Generic.List<U> values) { public U Find(U other) => other; }
        extension(int value) { public int Read() => 3; }
        extension(string text) { public int Read() => 4; }
    }"#,
        )
        .unwrap();
    assert_eq!(first.coverage, Coverage::Syntax);
    assert_eq!(reordered.coverage, Coverage::Syntax);
    assert!(first.facts[1..].iter().all(|fact| fact.unique));
    assert_ne!(first.facts[1].key, first.facts[2].key);
    assert_eq!(
        first.facts[1..]
            .iter()
            .map(|fact| &fact.key)
            .collect::<Vec<_>>(),
        reordered.facts[1..]
            .iter()
            .rev()
            .map(|fact| &fact.key)
            .collect::<Vec<_>>()
    );
}

#[test]
fn csharp_checked_operators_keep_distinct_tracking_keys_and_the_same_display_name() {
    let mut parser = parser();
    let first = parser
        .analyze(
            br#"struct Counter {
        public static Counter operator +(Counter a, Counter b) => a;
        public static Counter operator checked +(Counter a, Counter b) => b;
    }"#,
        )
        .unwrap();
    let reordered = parser
        .analyze(
            br#"struct Counter {
        public static Counter operator checked +(Counter left, Counter right) => left;
        public static Counter operator +(Counter left, Counter right) => right;
    }"#,
        )
        .unwrap();
    assert_eq!(first.coverage, Coverage::Syntax);
    assert!(
        first.facts[1..]
            .iter()
            .all(|fact| fact.name == "+" && fact.unique)
    );
    assert_eq!(first.facts[1].key, reordered.facts[2].key);
    assert_eq!(first.facts[2].key, reordered.facts[1].key);
    assert_ne!(first.facts[1].key, first.facts[2].key);
}

#[test]
fn csharp_top_level_calls_have_a_file_local_caller() {
    let text =
        "#if FEATURE\nStart();\n#else\nStop();\n#endif\nclass Worker { void Build() => Other(); }";
    let analysis = parser().analyze(text.as_bytes()).unwrap();
    let (ordinal, start) = analysis
        .facts
        .iter()
        .enumerate()
        .find(|(_, fact)| fact.name == "Top-level statements")
        .expect("the file has an entry-point bubble");
    assert_eq!(start.kind, "function");
    assert!(start.name_span.is_none());
    assert_eq!(
        &text[start.span.clone()],
        "#if FEATURE\nStart();\n#else\nStop();\n#endif"
    );
    let calls = analysis.calls.unwrap();
    assert_eq!(
        calls
            .sites
            .iter()
            .map(|site| site.owner.map(|owner| analysis.facts[owner].name.as_str()))
            .collect::<Vec<_>>(),
        [
            Some("Top-level statements"),
            Some("Top-level statements"),
            Some("Build")
        ]
    );
    assert_eq!(calls.sites[0].owner, Some(ordinal));
}

#[test]
fn csharp_operations_use_tokens_without_name_candidates() {
    let workspace = WorkspaceId::derive(&[b"csharp-operation-tokens"]);
    let languages = Languages::builtin().unwrap();
    let plan = CapturePlan::new(PolicyConfig::default(), &languages).unwrap();
    let path = "Counter.cs";
    let source = br#"Counter one = new(1);
Counter two = one + one;
class Counter {
    public Counter(int n) {}
    public static Counter operator +(Counter a, Counter b) => a;
}"#;
    let doc = Arc::new(
        Document::capture(
            workspace.clone(),
            path.into(),
            source,
            vec![parser().analyze(source).unwrap()],
            plan.policy().classify(path).unwrap().unwrap(),
        )
        .unwrap(),
    );
    let snapshot = plan.snapshot(workspace, vec![doc.clone()]).unwrap();
    let index = Structure::new(&snapshot);
    let start = &index
        .functions(path, "Top-level statements", 0)
        .unwrap()
        .items[0]
        .symbol;
    let calls = index.outgoing(&start.id, path, 0).unwrap().items;
    assert_eq!(
        calls
            .iter()
            .map(|call| call.name.as_deref())
            .collect::<Vec<_>>(),
        [Some("new"), Some("+")]
    );
    for call in calls {
        assert!(call.semantic_only);
        assert!(call.candidates.is_empty());
        let witnessed = index.call(&call.id).unwrap();
        assert_eq!(
            std::str::from_utf8(&source[witnessed.identifier.unwrap()]).unwrap(),
            call.spelling
        );
    }
    let plus = index.functions(path, "+", 0).unwrap().items.remove(0);
    assert_eq!(plus.symbol.name, "+");
    assert_eq!(plus.candidate_uses, 0);
    assert_eq!(index.source_actions(&doc, 1, 2, 0).unwrap().items.len(), 2);
}

#[test]
fn csharp_migrates_an_old_live_choice_only_for_a_unique_scope_and_name() {
    let workspace = WorkspaceId::derive(&[b"csharp-old-key"]);
    let plan = CapturePlan::new(PolicyConfig::default(), &Languages::builtin().unwrap()).unwrap();
    let path = "Counter.cs";
    let context = ContextId::derive(&[b"prev"]);
    let original = serde_json::to_string(&["class:Counter", "function:Read"]).unwrap();
    let old_key = serde_json::to_string(&(original, 0)).unwrap();
    for (text, expected) in [
        ("class Counter { int Read(int n) => n; }", true),
        (
            "class Counter { int Read(int n) => n; int Read(string s) => 0; }",
            false,
        ),
    ] {
        let doc = Arc::new(
            Document::capture(
                workspace.clone(),
                path.into(),
                text.as_bytes(),
                vec![parser().analyze(text.as_bytes()).unwrap()],
                plan.policy().classify(path).unwrap().unwrap(),
            )
            .unwrap(),
        );
        let old_tracking = EntityId::derive(&[
            doc.id().as_str().as_bytes(),
            context.as_str().as_bytes(),
            old_key.as_bytes(),
        ]);
        let snapshot = plan.snapshot(workspace.clone(), vec![doc.clone()]).unwrap();
        let index = Structure::new(&snapshot);
        let revived = index.resolve_context(&doc, old_tracking.as_str(), context.as_str());
        assert_eq!(
            revived.map(|symbol| symbol.name.as_str()),
            expected.then_some("Read")
        );
    }
}

#[test]
fn recognizes_csharp_entry_point_conventions() {
    let mut parser = parser();
    for source in [
        "Console.WriteLine(42);",
        "class App { static void Main() {} }",
        "class App { static int @Main(params string[] args) => args.Length; }",
        "namespace Demo; class App { static int Main(string[] args) => 0; }",
        "class App { static async System.Threading.Tasks.Task<int> Main(string[] args) => await Finish(); }",
    ] {
        assert!(
            parser.analyze(source.as_bytes()).unwrap().has_entry_point,
            "{source}"
        );
    }
    for source in [
        "using System; class App {}",
        "class App { void Main() {} }",
        "class App { static int main() => 0; }",
        "class App { static int Main<T>() => 0; }",
        "class Outer<T> { class App { static int Main() => 0; } }",
        "class App { static bool Main() => true; }",
        "class App { static async void Main() {} }",
        "class App { static int Main(string[] args, int extra) => 0; }",
        "class App { static int Main(string[,] args) => 0; }",
        "class App { static int Main(string[][] args) => 0; }",
        "class App { static int Main(ref string[] args) => 0; }",
        "class App { static extern void Main(); }",
    ] {
        assert!(
            !parser.analyze(source.as_bytes()).unwrap().has_entry_point,
            "{source}"
        );
    }
}

#[test]
fn conditional_method_bodies_open_as_functions_and_mark_main() {
    let source = r#"class Program {
    static int Main()
#if FAST
        => Fast();
#elif SLOW
        => Slow();
#else
        { return Slow(); }
#endif
    static partial void Declaration()
#if FAST
        ;
#else
        ;
#endif
}
"#;
    let analysis = parser().analyze(source.as_bytes()).unwrap();
    assert_eq!(analysis.coverage, Coverage::Syntax);
    assert!(analysis.has_entry_point);
    let main = analysis
        .facts
        .iter()
        .position(|fact| fact.name == "Main")
        .unwrap();
    let fact = &analysis.facts[main];
    assert_eq!(fact.kind, "function");
    assert!(source[fact.declaration_span.clone().unwrap()].ends_with("#endif"));
    assert_eq!(
        analysis
            .facts
            .iter()
            .find(|fact| fact.name == "Declaration")
            .unwrap()
            .kind,
        "signature"
    );
    let calls = analysis.calls.unwrap();
    assert_eq!(calls.sites.len(), 3);
    assert!(calls.sites.iter().all(|call| call.owner == Some(main)));
}

#[test]
fn top_level_directive_branches_recognize_statements_but_not_nested_code() {
    let mut parser = parser();
    for (source, expected) in [
        ("#if FLAG\nStart();\n#else\nStop();\n#endif\n", true),
        (
            "#if A\nclass A {}\n#elif B\n#if C\nStart();\n#endif\n#endif\n",
            true,
        ),
        (
            "#if FLAG\nusing System;\n#else\nclass Program {}\n#endif\n",
            false,
        ),
        ("#if A\n#if B\nclass Program {}\n#endif\n#endif\n", false),
        (
            "class Program { void Run() {\n#if FLAG\nStart();\n#endif\n} }",
            false,
        ),
    ] {
        let analysis = parser.analyze(source.as_bytes()).unwrap();
        assert_eq!(analysis.coverage, Coverage::Syntax, "{source}");
        assert_eq!(analysis.has_entry_point, expected, "{source}");
    }
}

#[test]
fn recognizes_nullable_main_parameter_and_still_checks_array_shape() {
    let mut parser = parser();
    for (parameters, expected) in [
        ("string[]? args", true),
        ("string?[]? args", true),
        ("string[,]? args", false),
        ("string[][]? args", false),
        ("ref string[]? args", false),
    ] {
        let source = format!("class App {{ static void Main({parameters}) {{}} }}");
        assert_eq!(
            parser.analyze(source.as_bytes()).unwrap().has_entry_point,
            expected,
            "{source}"
        );
    }
}

#[test]
fn recognizes_int32_as_the_result_of_task_main() {
    let mut parser = parser();
    for (returns, expected) in [
        ("Task<System.Int32>", true),
        (
            "global::System.Threading.Tasks.Task<global::System.Int32>",
            true,
        ),
        ("Task<Int32>", true),
        ("Task<System.Int64>", false),
        ("ValueTask<System.Int32>", false),
    ] {
        let source = format!("class App {{ static async {returns} Main() => await Finish(); }}");
        assert_eq!(
            parser.analyze(source.as_bytes()).unwrap().has_entry_point,
            expected,
            "{source}"
        );
    }
}

#[test]
fn reports_recovery_and_unsupported_encoding() {
    let mut parser = parser();
    assert_eq!(
        parser.analyze(b"class Broken {").unwrap().coverage,
        Coverage::Partial
    );
    assert_eq!(
        parser.analyze(&[255]).unwrap().coverage,
        Coverage::Unavailable
    );
}
