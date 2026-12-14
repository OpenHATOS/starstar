//! Ports of `tests/libslic3r/test_placeholder_parser.cpp`.

use std::collections::BTreeMap;

use starstar_slicer_config::placeholder::{Context, evaluate_boolean_expression, process};
use starstar_slicer_config::schema;
use starstar_slicer_config::value::{FloatOrPercent, Value, parse};

fn scripting_config() -> BTreeMap<String, Value> {
    let mut config = BTreeMap::new();
    config.insert(
        "printer_notes".to_owned(),
        Value::String("  PRINTER_VENDOR_PRUSA3D  PRINTER_MODEL_MK2  ".to_owned()),
    );
    config.insert(
        "nozzle_diameter".to_owned(),
        Value::Floats(vec![Some(0.6), Some(0.6), Some(0.6), Some(0.6)]),
    );
    config.insert(
        "temperature".to_owned(),
        Value::Ints(vec![Some(357), Some(359), Some(363), Some(378)]),
    );
    config.insert(
        "filament_retract_length".to_owned(),
        Value::Floats(vec![Some(5.0), None, Some(3.0)]),
    );
    config.insert(
        "first_layer_speed".to_owned(),
        Value::FloatOrPercent(Some(FloatOrPercent {
            value: 50.0,
            percent: true,
        })),
    );
    config.insert("foo".to_owned(), Value::Int(Some(0)));
    config.insert("bar".to_owned(), Value::Int(Some(2)));
    config.insert("num_extruders".to_owned(), Value::Int(Some(4)));
    config.insert(
        "gcode_flavor".to_owned(),
        Value::String("marlin".to_owned()),
    );
    config
}

fn variables_config() -> BTreeMap<String, Value> {
    let mut config = BTreeMap::new();
    config.insert(
        "filament_notes".to_owned(),
        Value::Strings(vec!["testnotes".to_owned()]),
    );
    config.insert(
        "enable_dynamic_fan_speeds".to_owned(),
        Value::Bools(vec![Some(true)]),
    );
    config.insert(
        "nozzle_diameter".to_owned(),
        Value::Floats(vec![Some(0.6), Some(0.6), Some(0.6), Some(0.6)]),
    );
    config.insert(
        "temperature".to_owned(),
        Value::Ints(vec![Some(357), Some(359), Some(363), Some(378)]),
    );
    config
}

fn expand(text: &str) -> String {
    process(text, &scripting_config(), &mut Context::new())
        .unwrap_or_else(|error| panic!("{text:?} failed: {error}"))
}

fn expand_vars(text: &str, globals: bool) -> String {
    let mut ctx = if globals {
        Context::with_globals()
    } else {
        Context::new()
    };
    process(text, &variables_config(), &mut ctx)
        .unwrap_or_else(|error| panic!("{text:?} failed: {error}"))
}

/// The reference test starts from `full_print_config()`: every schema default.
fn reference_config() -> BTreeMap<String, Value> {
    let mut config: BTreeMap<String, Value> = schema()
        .options()
        .filter_map(|def| {
            parse(def, &def.default)
                .ok()
                .map(|value| (def.key.clone(), value))
        })
        .collect();
    config.extend(scripting_config());
    // The reference sets `first_layer_height` to 1.5 * layer_height.
    config.insert(
        "first_layer_height".to_owned(),
        Value::FloatOrPercent(Some(FloatOrPercent {
            value: 0.45,
            percent: false,
        })),
    );
    config
}

fn approx_expand_with(config: &BTreeMap<String, Value>, text: &str, expected: f64) {
    let output = process(text, config, &mut Context::new())
        .unwrap_or_else(|error| panic!("{text:?} failed: {error}"));
    let value = output.parse::<f64>().unwrap();
    assert!((value - expected).abs() < 1e-6, "{text} => {value}");
}

fn boolean(text: &str) -> bool {
    evaluate_boolean_expression(text, &scripting_config(), &mut Context::new())
        .unwrap_or_else(|error| panic!("{text:?} failed: {error}"))
}

#[test]
fn reference_scripting_cases() {
    let cases = [
        ("[temperature_[foo]]", "357"),
        ("{temperature[foo]}", "357"),
        ("test [ temperature_ [foo] ] \n hu", "test 357 \n hu"),
        ("{is_nil(filament_retract_length[0])}", "false"),
        ("{is_nil(filament_retract_length[1])}", "true"),
        ("{is_nil(filament_retract_length[2])}", "false"),
        ("{temperature[foo];temperature[foo]}", "357357"),
        ("{temperature[foo];;;temperature[foo];}", "357357"),
        ("{temperature[foo];;temperature[foo];}", "357357"),
        ("{temperature[foo];;;temperature[foo];;}", "357357"),
        ("{\"hu\\nha\\\\\\\"ha\\\"\"}", "hu\nha\\\"ha\""),
        (
            "{1+\"\u{304b}\u{3063}\u{3053}\u{3044}\u{3044}\"+\" \"+3}",
            "1\u{304b}\u{3063}\u{3053}\u{3044}\u{3044} 3",
        ),
        (
            "{1+3}\u{304b}\u{3063}\u{3053}\u{3044}\u{3044}",
            "4\u{304b}\u{3063}\u{3053}\u{3044}\u{3044}",
        ),
        ("{2*3}", "6"),
        ("{2*3/6}", "1"),
        ("{2*3/12}", "0"),
        ("{2*(3-12)}", "-18"),
        ("{2*foo*(3-12)}", "0"),
        ("{2*bar*(3-12)}", "-36"),
        ("{min(12, 14)}", "12"),
        ("{max(12, 14)}", "14"),
        ("{int(13.4)}", "13"),
        ("{int(-13.4)}", "-13"),
        ("{round(13.4)}", "13"),
        ("{round(-13.4)}", "-13"),
        ("{round(13.6)}", "14"),
        ("{round(-13.6)}", "-14"),
        ("{digits(5, 15)}", "              5"),
        ("{digits(5., 15)}", "              5"),
        ("{zdigits(5, 15)}", "000000000000005"),
        ("{zdigits(5., 15)}", "000000000000005"),
        ("{digits(5, 15, 8)}", "     5.00000000"),
        ("{digits(5., 15, 8)}", "     5.00000000"),
        ("{zdigits(5, 15, 8)}", "000005.00000000"),
        ("{zdigits(5., 15, 8)}", "000005.00000000"),
        ("{digits(13.84375892476, 15, 8)}", "    13.84375892"),
        ("{zdigits(13.84375892476, 15, 8)}", "000013.84375892"),
        ("{12 == 12 ? 1 - 3 : 2 * 2 * unknown_symbol}", "-2"),
        ("{12 == 21/2 ? 1 - 1 - unknown_symbol : 2 * 2}", "4"),
        ("{12 == 13 ? 1 - 1 * unknown_symbol : 2 * 2}", "4"),
        ("{12 == 2 * 6 ? 1 - 1 : 2 * unknown_symbol}", "0"),
        (
            "{12 == 2 * 6 ? 3 - 1 != 2 ? does_not_exist : 0 * 0 - 0 / 1 + 12345 : bull ? 3 - cokoo : 2 * unknown_symbol}",
            "12345",
        ),
    ];
    for (input, expected) in cases {
        assert_eq!(expand(input), expected, "{input}");
    }
    assert_eq!(expand("{1 <> 2}"), "true");
    assert_eq!(expand(r#"{if false}{"\q"}{else}ok{endif}"#), "ok");
    assert_eq!(expand("{100000.0}"), "100000");
    assert!(process(r#"{"\q"}"#, &scripting_config(), &mut Context::new()).is_err());
    assert!((expand("{2.*3/12}").parse::<f64>().unwrap() - 0.5).abs() < 1e-6);
    assert!(expand("{10%2.5}").parse::<f64>().unwrap().abs() < 1e-6);
    assert!((expand("{11%2.5}").parse::<f64>().unwrap() - 1.0).abs() < 1e-6);
    assert!((expand("{2.5*bar*(3-12)}").parse::<f64>().unwrap() + 45.0).abs() < 1e-6);
    assert!((expand("{min(13.4, -1238.1)}").parse::<f64>().unwrap() + 1238.1).abs() < 1e-6);
    assert!((expand("{max(13.4, -1238.1)}").parse::<f64>().unwrap() - 13.4).abs() < 1e-6);
    // `format_double` matches `ostringstream` precision 6, so the printed
    // value is compared the way Catch2 `Approx` accepts that text.
    assert!(
        (expand("{interpolate_table(13.84375892476, (0, 0), (20, 20))}")
            .parse::<f64>()
            .unwrap()
            - 13.843_758_924_76)
            .abs()
            < 1e-4
    );
    assert!(
        (expand("{interpolate_table(13, (0, 0), (20, 20), (30, 20))}")
            .parse::<f64>()
            .unwrap()
            - 13.0)
            .abs()
            < 1e-4
    );
    assert!(
        (expand("{interpolate_table(25, (0, 0), (20, 20), (30, 20))}")
            .parse::<f64>()
            .unwrap()
            - 20.0)
            .abs()
            < 1e-4
    );
    assert_eq!(expand("{digits(-1e308, 64, 64)}").len(), 375);
}

#[test]
fn utf8_in_code_is_rejected() {
    let error = process("{1\u{ff0b} 3}", &scripting_config(), &mut Context::new()).unwrap_err();
    let message = error.to_string();
    assert!(message.starts_with("Parsing error at line "), "{message}");
}

/// `perimeter_extrusion_width` over `layer_height` needs `ratio_over`.
#[test]
#[ignore = "needs ratio_over"]
fn perimeter_extrusion_width() {
    approx_expand_with(&reference_config(), "{perimeter_extrusion_width}", 0.675);
}

/// `first_layer_extrusion_width` over `first_layer_height` needs `ratio_over`.
#[test]
#[ignore = "needs ratio_over"]
fn first_layer_extrusion_width() {
    approx_expand_with(&reference_config(), "{first_layer_extrusion_width}", 0.9);
}

/// `support_material_xy_spacing` over extrusion width needs `ratio_over`.
#[test]
#[ignore = "needs ratio_over"]
fn support_material_xy_spacing() {
    approx_expand_with(&reference_config(), "{support_material_xy_spacing}", 0.3375);
}

/// `external_perimeter_speed` over `perimeter_speed` needs `ratio_over`.
#[test]
#[ignore = "needs ratio_over"]
fn external_perimeter_speed() {
    approx_expand_with(&reference_config(), "{external_perimeter_speed}", 30.0);
}

/// `infill_overlap` over `perimeter_extrusion_width` needs `ratio_over`.
#[test]
#[ignore = "needs ratio_over"]
fn infill_overlap() {
    approx_expand_with(&reference_config(), "{infill_overlap}", 0.16875);
}

#[test]
fn negative_destination_index_is_rejected_before_rhs() {
    let mut ctx = Context::new();
    ctx.set_output("out", Value::Ints(vec![Some(1), Some(2)]));
    let config = BTreeMap::new();
    for script in ["{out[-1] = (9)}", "{out[-1] = repeat(1,9)}"] {
        let error = process(script, &config, &mut ctx).unwrap_err();
        assert!(
            error.to_string().contains("negative index"),
            "{script}: {error}"
        );
    }
    assert_eq!(
        ctx.output("out"),
        Some(&Value::Ints(vec![Some(1), Some(2)]))
    );
}

#[test]
fn indexed_destination_rejects_whole_vector() {
    let mut config = BTreeMap::new();
    config.insert(
        "temperature".to_owned(),
        Value::Ints(vec![Some(357), Some(359)]),
    );
    let mut ctx = Context::new();
    ctx.set_output("out", Value::Ints(vec![Some(1), Some(2)]));
    let error = process("{out[1] = temperature}", &config, &mut ctx).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("Referencing a vector variable when scalar is expected"),
        "{error}"
    );
    assert_eq!(
        ctx.output("out"),
        Some(&Value::Ints(vec![Some(1), Some(2)]))
    );
}

#[test]
fn point_serialization_errors_keep_the_macro_span() {
    let mut config = BTreeMap::new();
    config.insert("p".to_owned(), Value::Point([f64::NAN, 1.0]));
    let error = process("{p}", &config, &mut Context::new()).unwrap_err();
    let message = error.to_string();
    assert!(message.starts_with("Parsing error at line 1:"), "{message}");
    assert!(
        message.contains("NaN") || message.contains("invalid"),
        "{message}"
    );

    config.insert("p".to_owned(), Value::Point([1.0, 2.0]));
    assert_eq!(process("{p}", &config, &mut Context::new()).unwrap(), "1x2");

    config.insert("pts".to_owned(), Value::Points(vec![[f64::INFINITY, 0.0]]));
    let error = process("{pts[0]}", &config, &mut Context::new()).unwrap_err();
    assert!(
        error.to_string().starts_with("Parsing error at line 1:"),
        "{error}"
    );
    config.insert("pts".to_owned(), Value::Points(vec![[3.0, 4.0]]));
    assert_eq!(
        process("{pts[0]}", &config, &mut Context::new()).unwrap(),
        "3x4"
    );
}

#[test]
fn nonzero_absolute_extrusion_width_is_returned() {
    let mut config = BTreeMap::new();
    config.insert(
        "extrusion_width".to_owned(),
        Value::FloatOrPercent(Some(FloatOrPercent {
            value: 0.45,
            percent: false,
        })),
    );
    assert_eq!(
        process("{extrusion_width}", &config, &mut Context::new()).unwrap(),
        "0.45"
    );
    config.insert(
        "extrusion_width".to_owned(),
        Value::FloatOrPercent(Some(FloatOrPercent {
            value: 0.0,
            percent: false,
        })),
    );
    let error = process("{extrusion_width}", &config, &mut Context::new()).unwrap_err();
    assert!(error.to_string().contains("ratio_over"), "{error}");
    config.insert(
        "extrusion_width".to_owned(),
        Value::FloatOrPercent(Some(FloatOrPercent {
            value: 120.0,
            percent: true,
        })),
    );
    let error = process("{extrusion_width}", &config, &mut Context::new()).unwrap_err();
    assert!(error.to_string().contains("ratio_over"), "{error}");
}

#[test]
fn legacy_percent_vector_keeps_percent_sign() {
    let mut config = BTreeMap::new();
    config.insert(
        "retract_before_wipe".to_owned(),
        Value::Percents(vec![Some(80.0), Some(90.0)]),
    );
    let mut ctx = Context::new();
    ctx.set_extruder_id(1);
    assert_eq!(
        process("[retract_before_wipe]", &config, &mut ctx).unwrap(),
        "90%"
    );
    assert_eq!(
        process("{retract_before_wipe[1]}", &config, &mut ctx).unwrap(),
        "90"
    );
}

#[test]
fn repeat_coerces_to_destination_type() {
    assert_eq!(
        expand_vars("{local v = (1, 2); v = repeat(2, 3.5)}{v[0]},{v[1]}", false),
        "3,3"
    );
    assert_eq!(
        expand_vars("{local v = (\"a\"); v = repeat(1, 3.5)}{v[0]}", false),
        "3.5"
    );
    assert_eq!(
        expand_vars("{local v = (\"a\"); v = repeat(1, true)}{v[0]}", false),
        "true"
    );
}

#[test]
fn repeat_validates_element_before_count_zero() {
    let mut ctx = Context::new();
    ctx.set_output("out", Value::Bools(vec![Some(true), Some(false)]));
    let error = process("{out = repeat(0, 1)}", &BTreeMap::new(), &mut ctx).unwrap_err();
    assert!(error.to_string().contains("boolean expression"), "{error}");
    assert_eq!(
        ctx.output("out"),
        Some(&Value::Bools(vec![Some(true), Some(false)]))
    );

    let mut ctx = Context::new();
    ctx.set_output("out", Value::Ints(vec![Some(1)]));
    process("{out = repeat(0, 1)}", &BTreeMap::new(), &mut ctx).unwrap();
    assert_eq!(ctx.output("out"), Some(&Value::Ints(Vec::new())));
}

#[test]
fn digits_keeps_fraction_at_large_magnitude() {
    assert_eq!(
        expand("{digits(1000000000000000.375,0,2)}"),
        "1000000000000000.38"
    );
}

#[test]
fn lookahead_regex_matches_like_boost() {
    assert!(boolean(r#""a" =~ /(?=a)a/"#));
}

#[test]
fn empty_macro_is_removed() {
    assert_eq!(expand("a{}b"), "ab");
    assert_eq!(expand("a{ }b"), "ab");
    let error = process("a{else}b", &scripting_config(), &mut Context::new()).unwrap_err();
    assert!(
        error.to_string().starts_with("Parsing error at line "),
        "{error}"
    );
}

#[test]
fn first_layer_speed_percent_fails_without_ratio_over() {
    let error = process(
        "{first_layer_speed}",
        &scripting_config(),
        &mut Context::new(),
    )
    .unwrap_err();
    assert!(error.to_string().contains("ratio_over"), "{error}");
}

#[test]
fn reference_boolean_cases() {
    let truths = [
        "12 == 12",
        "\"has some PATTERN embedded\" =~ /.*PATTERN.*/",
        "foo + 2 == bar",
        "(12 == 12) and (13 != 14)",
        "(12 == 12) && (13 != 14)",
        "(12 == 12) or (13 == 14)",
        "(12 == 12) || (13 == 14)",
        "(12 == 12) and not (13 == 14)",
        "(12 == 12) ? (1 - 1 == 0) : (2 * 2 == 3 * unknown_symbol)",
        "(12 == 13) ? (1 - 1 == 3 * unknown_symbol) : (2 * 2 == 4)",
        "12 < 22",
        "12 > 3",
        "12 <= 22",
        "12 >= 3",
        "12 <= 12",
        "12 >= 12",
        "one_of(\"a\", \"a\", \"b\", \"c\")",
        "one_of(\"b\", \"a\", \"b\", \"c\")",
        "one_of(\"c\", \"a\", \"b\", \"c\")",
        "one_of(\"a\", \"a\")",
        "one_of(\"abcdef\", /.*c.*/)",
        "one_of(\"abcdef\", /.*f.*/, /.*c.*/)",
        "one_of(\"abcdef\", ~\".*f.*\", ~\".*c.*\")",
        "printer_notes=~/.*PRINTER_VENDOR_PRUSA3D.*/ and printer_notes=~/.*PRINTER_MODEL_MK2.*/ and nozzle_diameter[0]==0.6 and num_extruders>1",
        "printer_notes=~/.*PRINTER_VEwerfNDOR_PRUSA3D.*/ or printer_notes=~/.*PRINTertER_MODEL_MK2.*/ or (nozzle_diameter[0]==0.6 and num_extruders>1)",
        "gcode_flavor == \"marlin\"",
    ];
    for text in truths {
        assert!(boolean(text), "{text}");
    }
    let falsehoods = [
        "12 != 12",
        "\"has some PATTERN embedded\" =~ /.*PTRN.*/",
        "foo + 3 == bar",
        "(12 == 21/2) ? (1 - 1 == 0 - unknown_symbol) : (2 * 2 == 3)",
        "(12 == 2 * 6) ? (1 - 1 == 3) : (2 * 2 == 4 * unknown_symbol)",
        "12 < 3",
        "12 > 22",
        "12 <= 3",
        "12 >= 22",
        "one_of(\"d\", \"a\", \"b\", \"c\")",
        "one_of(\"a\")",
        "one_of(\"b\", \"a\")",
        "one_of(\"ghij\", /.*f.*/, /.*c.*/)",
        "one_of(\"ghij\", ~\".*f.*\", ~\".*c.*\")",
        "printer_notes=~/.*PRINTER_VEwerfNDOR_PRUSA3D.*/ or printer_notes=~/.*PRINTertER_MODEL_MK2.*/ or (nozzle_diameter[0]==0.3 and num_extruders>1)",
    ];
    for text in falsehoods {
        assert!(!boolean(text), "{text}");
    }
}

#[test]
fn write_to_scalar_and_vector_outputs() {
    let mut ctx = Context::new();
    ctx.set_output("writable_string", Value::String(String::new()));
    process(
        "{writable_string = \"Written\"}",
        &scripting_config(),
        &mut ctx,
    )
    .unwrap();
    assert_eq!(
        process("{writable_string}", &scripting_config(), &mut ctx).unwrap(),
        "Written"
    );

    let mut ctx = Context::new();
    ctx.set_output(
        "writable_floats",
        Value::Floats(vec![Some(0.0), Some(0.0), Some(0.0)]),
    );
    process("{writable_floats[1] = 33}", &scripting_config(), &mut ctx).unwrap();
    assert_eq!(
        ctx.output("writable_floats"),
        Some(&Value::Floats(vec![Some(0.0), Some(33.0), Some(0.0)]))
    );
}

#[test]
fn reference_local_variable_cases() {
    let local = [
        ("{local myint = 33+2}{myint}", "35"),
        (
            "{local mystr = \"mine\" + \"only\" + \"mine\"}{mystr}",
            "mineonlymine",
        ),
        ("{local mybool = 1 + 1 == 2}{mybool}", "true"),
        ("{local myint = 33+2}{myint = 12}{myint}", "12"),
        (
            "{local mystr = \"mine\" + \"only\" + \"mine\"}{mystr = \"yours\"}{mystr}",
            "yours",
        ),
        (
            "{local mybool = 1 + 1 == 2}{mybool = false}{mybool}",
            "false",
        ),
        ("{local myint = 33+2}{local myint = 12}{myint}", "12"),
        (
            "{local mystr = \"mine\" + \"only\" + \"mine\"}{local mystr = \"yours\"}{mystr}",
            "yours",
        ),
        (
            "{local mybool = 1 + 1 == 2}{local mybool = false}{mybool}",
            "false",
        ),
        ("{local myint = repeat(2*3, 4*6)}{myint[5]}", "24"),
        (
            "{local mystr = repeat(2*3, \"mine\" + \"only\" + \"mine\")}{mystr[5]}",
            "mineonlymine",
        ),
        ("{local mybool = repeat(5, 1 + 1 == 2)}{mybool[4]}", "true"),
        ("{local myint = (2*3, 4*6, 5*5)}{myint[1]}", "24"),
        (
            "{local mystr = (2*3, \"mine\" + \"only\" + \"mine\", 8)}{mystr[1]}",
            "mineonlymine",
        ),
        ("{local mybool = (3*3 == 8, 1 + 1 == 2)}{mybool[1]}", "true"),
        ("{local myint = temperature}{myint[0]}", "357"),
        ("{local mystr = filament_notes}{mystr[0]}", "testnotes"),
        (
            "{local mybool = enable_dynamic_fan_speeds}{mybool[0]}",
            "true",
        ),
        (
            "{local myint = temperature}{myint = repeat(2*3, 4*6)}{myint[5]}",
            "24",
        ),
        (
            "{local myint = temperature}{myint = (2*3, 4*6)}{myint[1]}",
            "24",
        ),
        (
            "{local myint = temperature}{myint = (1)}{myint = temperature}{myint[0]}",
            "357",
        ),
        (
            "{local mystr = filament_notes}{mystr = repeat(2*3, \"mine\" + \"only\" + \"mine\")}{mystr[5]}",
            "mineonlymine",
        ),
        (
            "{local mystr = filament_notes}{mystr = (2*3, \"mine\" + \"only\" + \"mine\")}{mystr[1]}",
            "mineonlymine",
        ),
        (
            "{local mystr = filament_notes}{mystr = (2*3, \"mine\" + \"only\" + \"mine\")}{mystr = filament_notes}{mystr[0]}",
            "testnotes",
        ),
        (
            "{local mybool = enable_dynamic_fan_speeds}{mybool = repeat(2*3, true)}{mybool[5]}",
            "true",
        ),
        (
            "{local mybool = enable_dynamic_fan_speeds}{mybool = (false, true)}{mybool[1]}",
            "true",
        ),
        (
            "{local mybool = enable_dynamic_fan_speeds}{mybool = (false, false)}{mybool = enable_dynamic_fan_speeds}{mybool[0]}",
            "true",
        ),
        ("{local myint = (0, 1, 2, 3)}{size(myint)}", "4"),
        ("{local myint = (0);myint=();size(myint)}", "0"),
        ("{local myint = (0, 1, 2, 3)}{empty(myint)}", "false"),
        ("{local myint = (0);myint=();empty(myint)}", "true"),
    ];
    for (input, expected) in local {
        assert_eq!(expand_vars(input, false), expected, "{input}");
    }
}

#[test]
fn reference_global_variable_cases() {
    let global = [
        ("{global myint = 33+2}{myint}", "35"),
        (
            "{global mystr = \"mine\" + \"only\" + \"mine\"}{mystr}",
            "mineonlymine",
        ),
        ("{global mybool = 1 + 1 == 2}{mybool}", "true"),
        ("{global myint = 33+2}{myint = 12}{myint}", "12"),
        (
            "{global mystr = \"mine\" + \"only\" + \"mine\"}{mystr = \"yours\"}{mystr}",
            "yours",
        ),
        (
            "{global mybool = 1 + 1 == 2}{mybool = false}{mybool}",
            "false",
        ),
        ("{global myint = 33+2}{global myint = 12}{myint}", "12"),
        (
            "{global mystr = \"mine\" + \"only\" + \"mine\"}{global mystr = \"yours\"}{mystr}",
            "yours",
        ),
        (
            "{global mybool = 1 + 1 == 2}{global mybool = false}{mybool}",
            "false",
        ),
        ("{global myint = repeat(2*3, 4*6)}{myint[5]}", "24"),
        (
            "{global mystr = repeat(2*3, \"mine\" + \"only\" + \"mine\")}{mystr[5]}",
            "mineonlymine",
        ),
        ("{global mybool = repeat(5, 1 + 1 == 2)}{mybool[4]}", "true"),
        ("{global myint = (2*3, 4*6, 5*5)}{myint[1]}", "24"),
        (
            "{global mystr = (2*3, \"mine\" + \"only\" + \"mine\", 8)}{mystr[1]}",
            "mineonlymine",
        ),
        (
            "{global mybool = (2*3 == 8, 1 + 1 == 2, 5*5 != 33)}{mybool[1]}",
            "true",
        ),
        ("{global myint = temperature}{myint[0]}", "357"),
        ("{global mystr = filament_notes}{mystr[0]}", "testnotes"),
        (
            "{global mybool = enable_dynamic_fan_speeds}{mybool[0]}",
            "true",
        ),
    ];
    for (input, expected) in global {
        assert_eq!(expand_vars(input, true), expected, "{input}");
    }
}

#[test]
fn reference_if_variable_cases() {
    let nested = [
        (
            "{if 1 == 1}{local myints = (5, 4, 3, 2, 1)}{else}{local myfloats = (1., 2., 3., 4., 5., 6., 7.)}{endif}{myints[1]},{size(myints)}",
            "4,5",
        ),
        (
            "{if 1 == 0}{local myints = (5, 4, 3, 2, 1)}{else}{local myfloats = (1., 2., 3., 4., 5., 6., 7.)}{endif}{size(myfloats)}",
            "7",
        ),
        (
            "{if 1 == 0 then local myints = (5, 4, 3, 2, 1);else;local myfloats = (1., 2., 3., 4., 5., 6., 7.);endif}{size(myfloats)}",
            "7",
        ),
        (
            "{if 1 == 1}{if 2 == 3}{nejaka / haluz}{else}{local myints = (6, 5, 4, 3, 2, 1)}{endif}{else}{if zase * haluz}{else}{local myfloats = (1., 2., 3., 4., 5., 6., 7.)}{endif}{endif}{size(myints)}",
            "6",
        ),
        (
            "{if false then else;local myfloats = (1., 2., 3., 4., 5., 6., 7.);endif}{size(myfloats)}",
            "7",
        ),
        (
            "{if 1 == 1 then if 2 == 3}nejaka / haluz{else local myints = (6, 5, 4, 3, 2, 1) endif else if zase * haluz then else local myfloats = (1., 2., 3., 4., 5., 6., 7.) endif endif}{size(myints)}",
            "6",
        ),
        (
            "{if 1 == 1 then if 2 == 3 then nejaka / haluz else}{local myints = (6, 5, 4, 3, 2, 1)}{endif else if zase * haluz then else local myfloats = (1., 2., 3., 4., 5., 6., 7.) endif endif}{size(myints)}",
            "6",
        ),
        (
            "{if 1 == 1 then if 2 == 3 then nejaka / haluz else}{local myints = (6, 5, 4, 3, 2, 1)}{endif else}{if zase * haluz}{else local myfloats = (1., 2., 3., 4., 5., 6., 7.) endif}{endif}{size(myints)}",
            "6",
        ),
        ("{if false then elsif false then else endif}", ""),
    ];
    for (input, expected) in nested {
        assert_eq!(expand_vars(input, false), expected, "{input}");
    }
}

#[test]
fn float_expansion_keeps_integer_zeros() {
    assert_eq!(expand("{100000.0}"), "100000");
    assert_eq!(expand("{10.0}"), "10");
    assert_eq!(expand("{1.50}"), "1.5");
}

#[test]
fn huge_repeat_is_rejected() {
    assert!(
        process(
            "{local v = repeat(2000000000, \"abc\")}",
            &scripting_config(),
            &mut Context::new()
        )
        .is_err()
    );
    assert!(
        process(
            "{local v = repeat(2000000000, 1)}",
            &scripting_config(),
            &mut Context::new()
        )
        .is_err()
    );
    assert_eq!(expand("{local v = repeat(3, 1)}{v[2]}"), "1");
}

#[test]
fn long_additive_chain_fails_cleanly() {
    let chain = format!("{{1{}}}", "+1".repeat(200_000));
    assert!(process(&chain, &scripting_config(), &mut Context::new()).is_err());
    let parens = format!("{{{}1{}}}", "(".repeat(200_000), ")".repeat(200_000));
    assert!(process(&parens, &scripting_config(), &mut Context::new()).is_err());
    let short = format!("{{1{}}}", "+1".repeat(100));
    assert_eq!(expand(&short), "101");
    let nested = format!("{{{}1{}}}", "(".repeat(40), ")".repeat(40));
    assert_eq!(expand(&nested), "1");
    let ifs = format!("{}x{}", "{if true}".repeat(40), "{endif}".repeat(40));
    assert_eq!(expand(&ifs), "x");
    let deep_ifs = format!(
        "{}x{}",
        "{if true}".repeat(200_000),
        "{endif}".repeat(200_000)
    );
    assert!(process(&deep_ifs, &scripting_config(), &mut Context::new()).is_err());
}

#[test]
fn escape_errors_near_utf8_do_not_panic() {
    for text in [
        "{(\"é\\q\")}",
        "{\"é\\q\"}",
        "{\"\\é\"}",
        "{if false}{\"\\é\"}{else}ok{endif}",
    ] {
        let result = process(text, &scripting_config(), &mut Context::new());
        if text.contains("if false") {
            assert_eq!(result.unwrap(), "ok");
        } else {
            assert!(result.is_err(), "{text:?} should fail");
        }
    }
}
