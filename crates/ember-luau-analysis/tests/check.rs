use ember_luau_analysis::Checker;

const DEFS: &str = r#"
declare input: {
    axis: (negative: string, positive: string) -> number,
    pressed: (action: string) -> boolean,
}
"#;

#[test]
fn a_misspelled_function_and_a_wrong_argument_are_found() {
    let mut checker = Checker::new(DEFS).unwrap();
    checker.set_file(
        "a.luau",
        "local x = input.axes(\"a\", \"b\")\nlocal y = input.pressed(3)\nprint(inptu, x, y)\n",
    );
    let found = checker.check("a.luau");
    for p in &found {
        println!("{p:?}");
    }
    assert!(found.iter().any(|p| p.line == 0), "axes");
    assert!(found.iter().any(|p| p.line == 1), "a number for a string");
    assert!(found.iter().any(|p| p.line == 2), "an unknown global");
}

#[test]
fn a_table_lists_its_functions_and_a_name_has_a_type() {
    let mut checker = Checker::new(DEFS).unwrap();
    checker.set_file("a.luau", "local n = input.");
    let found = checker.complete("a.luau", 0, 16);
    println!("{found:?}");
    assert!(
        found
            .iter()
            .any(|c| c.name == "axis" && c.kind.contains("number"))
    );
    checker.set_file("a.luau", "local n = input.axis(\"a\", \"b\")\n");
    assert_eq!(checker.hover("a.luau", 0, 6).as_deref(), Some("number"));
}

#[test]
fn a_scripts_own_table_may_grow_unless_it_is_strict() {
    let mut checker = Checker::new(DEFS).unwrap();
    let grows = "local s = { a = 1 }\ns.b = 2\nprint(s.c, math.flor(1))\n";
    checker.set_file("a.luau", grows);
    let found = checker.check("a.luau");
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].message.contains("flor"), "{found:?}");
    checker.set_file("a.luau", &format!("--!strict\n{grows}"));
    assert!(checker.check("a.luau").len() > 1);
}

#[test]
fn the_checker_and_the_vm_are_the_same_luau() {
    let lock = include_str!("../../../Cargo.lock");
    assert!(
        lock.contains("+luau748"),
        "luau0-src moved: update vendor/ (see its README)"
    );
}
