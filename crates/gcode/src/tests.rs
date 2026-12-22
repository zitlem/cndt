// SPDX-License-Identifier: AGPL-3.0-or-later
use super::*;

fn moves(plot: &Backplot) -> Vec<Move> {
    plot.program
        .operations
        .iter()
        .flat_map(|o| &o.steps)
        .filter_map(|s| match s {
            Step::Move(m) => Some(m.clone()),
            Step::Event(_) => None,
        })
        .collect()
}

fn end(motion: &Move) -> [f64; 3] {
    match motion {
        Move::Rapid { to } | Move::Linear { to, .. } | Move::Arc { to, .. } => [to.x, to.y, to.z],
        _ => [f64::NAN; 3],
    }
}

fn near(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9)
}

#[test]
fn reads_a_mazak_program_with_tools_and_lines() {
    let plot = interpret(
        "<PART1>\nG21 G17 G90\nT5 M6\nG54\nG0 X0 Y0\nG43 Z10. H5\nG1 Z-1. F100\nX20. (EDGE)\nM30\nX99.\n",
        true,
    );
    assert_eq!(plot.lines, vec![6, 7, 8]);
    assert!(!plot.incomplete());
    assert_eq!(plot.program.operations[1].name, "T5");
    assert!(near(end(&moves(&plot)[2]), [20.0, 0.0, -1.0]));
}

#[test]
fn inch_programs_come_out_in_millimetres() {
    let plot = interpret("G20 G90 G0 X1. Y2. Z0.5\n", false);
    assert!(near(end(&moves(&plot)[0]), [25.4, 50.8, 12.7]));
    let assumed = interpret("G0 X1 Y0 Z0\n", true);
    assert!(near(end(&moves(&assumed)[0]), [25.4, 0.0, 0.0]));
    assert!(
        assumed
            .notes
            .iter()
            .any(|n| n.text.contains("read as inch"))
    );
}

#[test]
fn radius_arcs_take_the_short_or_long_way() {
    for (word, y) in [("R10.", 0.0), ("R-10.", 10.0)] {
        let plot = interpret(
            &format!("G21 G0 X10. Y0 Z0\nG3 X0 Y10. {word} F50\n"),
            false,
        );
        let Move::Arc { center, .. } = moves(&plot)[1] else {
            panic!("not an arc");
        };
        assert!((center.y - y).abs() < 1e-9, "{word}: {center:?}");
    }
}

#[test]
fn drilling_returns_to_the_chosen_level() {
    let plot = interpret(
        "G21 G90 G0 X0 Y0 Z50.\nG99 G81 X5. R2. Z-10. F80\nG98 X15.\nG80\n",
        false,
    );
    let ends: Vec<_> = moves(&plot).iter().map(end).collect();
    assert!(near(ends[4], [5.0, 0.0, 2.0]));
    assert!(near(ends[8], [15.0, 0.0, 50.0]));
    assert!(!plot.incomplete());
}

#[test]
fn nothing_joins_across_a_move_home_or_an_unknown_block() {
    let plot = interpret(
        "G21 G0 X0 Y0 Z0\nG91 G28 Z0\nG90 G0 X5.\nG68 X0 Y0 R5.\nG1 X9. F10\n",
        false,
    );
    // After G28 the height is unknown, and after the macro line everything is.
    assert_eq!(moves(&plot).len(), 1);
    assert!(plot.incomplete());
}

#[test]
fn unknown_codes_are_listed_with_their_line() {
    let plot = interpret("G21\nG68.5 X0\n", false);
    assert_eq!(plot.notes[0].line, 2);
    assert_eq!(plot.notes[0].text, "G68.5 is not drawn yet");
    assert!(plot.incomplete());
}

#[test]
fn garbage_never_panics() {
    for text in [
        "X", "G", "/", "<", "((", "G2 X1", "G81 X1", "M6", "ÆØ", "X1e999",
    ] {
        let _ = interpret(text, false);
    }
}

#[test]
fn a_full_circle_is_drawn_and_closes() {
    let plot = interpret("G21 G0 X10. Y0 Z0\nG2 I-10. F100\nG1 X10. Y0\n", false);
    // No axis word on the arc line: still a full circle.
    let (segments, _) = plot.segments();
    assert!(segments.len() > 90, "{}", segments.len());
}

fn ends(plot: &Backplot) -> Vec<[f64; 3]> {
    moves(plot).iter().map(end).collect()
}

#[test]
fn loops_jumps_and_expressions_run() {
    let plot = interpret(
        "G21 G0 X0 Y0 Z0\n#1=0\nWHILE[#1LT3]DO1\n#1=#1+1\nG1 X[#1*10] Y[SIN[30.]*2] F100\nEND1\n\
         IF[#1EQ3]GOTO20\nG1 X999.\nN20 IF[#2EQ#0]THEN#3=ROUND[2.6]\nG1 Z-#3\nM30\n",
        false,
    );
    assert!(!plot.incomplete(), "{:?}", plot.notes);
    let ends = ends(&plot);
    assert_eq!(ends.len(), 5);
    assert!(near(ends[3], [30.0, 1.0, 0.0]));
    assert!(near(ends[4], [30.0, 1.0, -3.0]));
    assert_eq!(plot.lines, vec![1, 5, 5, 5, 10]);
}

#[test]
fn subprograms_and_macros_run_and_keep_their_own_locals() {
    let plot = interpret(
        "G21 G90 G0 X0 Y0 Z0\n#1=7\nM98 P100 L2\nG65 P200 X4. Z-1.\nG1 X#1\nM30\n\
         O100\nG91 G1 Y5. F10\nG90\nM99\nO200\n#1=1\nG1 X#24 Z#26\nM99\n",
        false,
    );
    assert!(!plot.incomplete(), "{:?}", plot.notes);
    let ends = ends(&plot);
    assert!(near(ends[2], [0.0, 10.0, 0.0]));
    assert!(near(ends[3], [4.0, 10.0, -1.0]));
    assert!(near(ends[4], [7.0, 10.0, -1.0]));
}

#[test]
fn called_files_are_asked_for_and_missing_ones_listed() {
    let main = "G21 G0 X0 Y0 Z0\nM98 <SUB>\nM98 P5\nM30\n";
    let plot = interpret_with(main, false, &mut |called| {
        (*called == Called::Name(String::from("SUB"))).then(|| String::from("G1 X3. F9\nM99\n"))
    });
    assert_eq!(plot.lines, vec![1, 2]);
    assert_eq!(plot.notes.len(), 1);
    assert!(plot.notes[0].text.contains("program 5 is called"));
}

#[test]
fn what_only_the_machine_knows_is_never_guessed() {
    // An unknown position is not drawn; an unknown decision ends the drawing.
    let plot = interpret(
        "G21 G0 X0 Y0 Z0\nG1 X#5021 F10\nG1 X1.\nG1 X2.\nIF[#100GT0]GOTO9\nG1 X3.\nN9\n",
        false,
    );
    assert_eq!(ends(&plot).len(), 3);
    assert!(plot.notes.iter().any(|n| n.text.contains("stops here")));
}

#[test]
fn endless_loops_and_recursion_end() {
    for text in [
        "WHILE[1EQ1]DO1\nEND1\n",
        "N1 GOTO1\n",
        "O1\nM98 P1\n",
        "#1=[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[1\n",
        "#1=1/0\n",
    ] {
        assert!(interpret(text, false).incomplete(), "{text}");
    }
}

#[test]
fn an_undecidable_macro_call_is_skipped_but_an_alarm_stops() {
    let text = |inside: &str| {
        format!(
            "G21 G0 X0 Y0 Z0\n#1=4\nG65 P9\nG90 G0 X#1 Y0 Z0\nG1 X9. F5\nM30\nO9\n{inside}\nG1 X99.\nM99\n"
        )
    };
    let skipped = interpret(&text("IF[#500GT0]GOTO1"), false);
    assert_eq!(
        ends(&skipped),
        vec![[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [9.0, 0.0, 0.0]]
    );
    assert!(skipped.incomplete());
    let alarm = interpret(&text("#3000=1"), false);
    assert_eq!(ends(&alarm).len(), 1);
}

#[test]
fn arcs_in_the_xz_and_yz_planes_are_drawn_as_chords() {
    // A quarter turn of radius 10 about the origin. In G18 the plane is ZX:
    // G3 turns from Z towards X, so from +X it goes on to -Z. In G19 it is
    // YZ, and G3 turns from +Y to +Z.
    for (text, start, end, across) in [
        (
            "G18 G3 X0 Z-10. I-10. K0 F50",
            [10.0, 0.0, 0.0],
            [0.0, 0.0, -10.0],
            1,
        ),
        (
            "G19 G3 Y0 Z10. J-10. K0 F50",
            [0.0, 10.0, 0.0],
            [0.0, 0.0, 10.0],
            0,
        ),
    ] {
        let program = format!(
            "G21 G90 G0 X{} Y{} Z{}\n{text}\n",
            start[0], start[1], start[2]
        );
        let plot = interpret(&program, false);
        assert!(!plot.incomplete(), "{:?}", plot.notes);
        let points = ends(&plot);
        assert!(points.len() > 10, "{points:?}");
        assert!(near(points[points.len() - 1], end), "{text}: {points:?}");
        for p in &points[1..] {
            assert!((p[0].hypot(p[1]).hypot(p[2]) - 10.0).abs() < 1e-9, "{p:?}");
            assert!(p[across].abs() < 1e-9, "{p:?}");
        }
        // The short way round: nothing leaves the quadrant.
        let low = [0, 1, 2].map(|a| f64::min(start[a], end[a]) - 1e-9);
        let high = [0, 1, 2].map(|a| f64::max(start[a], end[a]) + 1e-9);
        assert!(
            points
                .iter()
                .all(|p| (0..3).all(|a| (low[a]..=high[a]).contains(&p[a]))),
            "{text}: {points:?}"
        );
        assert!(plot.lines[1..].iter().all(|l| *l == 2));
    }
}

#[test]
fn a_drilling_cycle_in_another_plane_is_not_drawn() {
    let plot = interpret("G21 G18 G90 G0 X0 Y0 Z50.\nG81 X5. R2. Z-10. F80\n", false);
    assert!(plot.incomplete());
    assert_eq!(moves(&plot).len(), 1);
}
