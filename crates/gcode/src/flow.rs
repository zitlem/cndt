// SPDX-License-Identifier: AGPL-3.0-or-later
//! Running the blocks of a program in the order a control would: variables,
//! `IF`, `GOTO`, `WHILE`, subprograms (M98, M99) and macro calls (G65).

use std::collections::BTreeMap;
use std::rc::Rc;

use crate::expr::{Failure, Reader, number_of};
use crate::{State, Value, code_of, tenths};

/// A program called by another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Called {
    /// By program (work) number, as `M98 P1001` does.
    Number(u32),
    /// By name, as Mazak's `M98 <NAME>` does.
    Name(String),
}

/// What `#3000=` does.
const ALARM: Failure = "the program raises an alarm";
/// How many blocks a run may take, so an endless loop ends.
const BLOCKS: u32 = 400_000;
/// How many moves a drawing may hold.
const MOVES: usize = 400_000;
/// How deeply calls may nest.
const CALLS: usize = 10;

/// One file's blocks, without comments, and where its programs and
/// sequence numbers are.
struct Source {
    name: String,
    code: Vec<String>,
    /// Line of each `O` number.
    programs: BTreeMap<u32, usize>,
}

impl Source {
    fn new(name: String, text: &str) -> Self {
        let code: Vec<String> = text.lines().map(code_of).collect();
        let mut programs = BTreeMap::new();
        for (line, block) in code.iter().enumerate() {
            if let Some(number) = label(block, 'O') {
                programs.entry(number).or_insert(line);
            }
        }
        Self {
            name,
            code,
            programs,
        }
    }
}

/// The number after `letter` at the start of a block.
fn label(block: &str, letter: char) -> Option<u32> {
    let digits = block.trim_start_matches('/').strip_prefix(letter)?;
    let end = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    digits[..end].parse().ok()
}

/// A block without its sequence number.
fn body(block: &str) -> &str {
    match block.strip_prefix('N') {
        Some(rest) if rest.starts_with(|c: char| c.is_ascii_digit()) => {
            rest.trim_start_matches(|c: char| c.is_ascii_digit())
        }
        _ => block,
    }
}

/// A running program.
struct Frame {
    source: Rc<Source>,
    start: usize,
    next: usize,
    /// Runs left after this one.
    repeats: u32,
    /// The caller's local variables, restored after a macro.
    saved: Option<BTreeMap<u32, Value>>,
    /// The arguments each run of a macro starts with.
    arguments: BTreeMap<u32, Value>,
    /// The line of each open `WHILE`, by its `DO` number.
    loops: BTreeMap<u32, usize>,
}

/// What a block asks the run to do next.
enum Then {
    Continue,
    Call(Call),
    Return(Option<u32>),
    End,
}

struct Call {
    program: Called,
    repeats: u32,
    /// `Some` for a macro (G65), which has its own local variables.
    arguments: Option<BTreeMap<u32, Value>>,
}

/// The local variable each argument letter of `G65` sets.
fn argument(letter: char) -> Option<u32> {
    const LETTERS: &str = "ABCIJKDEFHMQRSTUVWXYZ";
    const NUMBERS: [u32; 21] = [
        1, 2, 3, 4, 5, 6, 7, 8, 9, 11, 13, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26,
    ];
    LETTERS.find(letter).map(|i| NUMBERS[i])
}

pub(crate) fn run(state: &mut State, text: &str, find: &mut dyn FnMut(&Called) -> Option<String>) {
    let main = Rc::new(Source::new(String::new(), text));
    let mut stack = vec![Frame {
        source: main,
        start: 0,
        next: 0,
        repeats: 0,
        saved: None,
        arguments: BTreeMap::new(),
        loops: BTreeMap::new(),
    }];
    let mut blocks = 0;
    loop {
        let depth = stack.len();
        let Some(frame) = stack.last_mut() else {
            return;
        };
        if state.stopped {
            return;
        }
        let source = Rc::clone(&frame.source);
        let at = frame.next;
        let Some(code) = source.code.get(at) else {
            // A called program that runs off its end returns.
            if depth == 1 {
                return;
            }
            finish(state, &mut stack, None);
            continue;
        };
        frame.next += 1;
        if depth == 1 {
            state.line = u32::try_from(at + 1).unwrap_or(u32::MAX);
        }
        state.inside.clone_from(&source.name);
        blocks += 1;
        if blocks > BLOCKS || state.lines.len() > MOVES {
            state.stop("the program runs too long (an endless loop?)");
            return;
        }
        match block(state, frame, at, code) {
            Ok(Then::Continue) => {}
            Ok(Then::End) => return,
            Ok(Then::Return(to)) => {
                if stack.len() == 1 {
                    return;
                }
                finish(state, &mut stack, to);
            }
            Ok(Then::Call(call)) => {
                if stack.len() > CALLS {
                    state.stop("calls nested too deeply");
                    return;
                }
                enter(state, &mut stack, call, find);
            }
            Err(why) => abandon(state, &mut stack, why),
        }
    }
}

/// Something in the run cannot be decided. Inside a macro call (G65), that
/// call is given up and its caller goes on, with the position and the common
/// variables forgotten, since the macro may have moved or set anything.
/// Elsewhere the drawing ends here. An alarm always ends it.
fn abandon(state: &mut State, stack: &mut Vec<Frame>, why: Failure) {
    let call = stack.iter().position(|frame| frame.saved.is_some());
    match call {
        Some(at) if why != ALARM => {
            state.lost(format!(
                "{why}: the rest of this macro call is skipped, taken to return as usual"
            ));
            if let Some(locals) = stack.drain(at..).next().and_then(|frame| frame.saved) {
                state.variables.locals = locals;
            }
            state.variables.commons.clear();
        }
        _ => state.stop(why),
    }
}

/// Ends the running program: again if it has repeats left, else back to the
/// caller, at sequence number `to` if one is given.
fn finish(state: &mut State, stack: &mut Vec<Frame>, to: Option<u32>) {
    if let Some(frame) = stack.last_mut()
        && frame.repeats > 0
    {
        frame.repeats -= 1;
        frame.next = frame.start;
        frame.loops.clear();
        if frame.saved.is_some() {
            state.variables.locals.clone_from(&frame.arguments);
        }
        return;
    }
    let Some(done) = stack.pop() else { return };
    if let Some(locals) = done.saved {
        state.variables.locals = locals;
    }
    if let (Some(number), Some(caller)) = (to, stack.last_mut()) {
        jump(state, caller, number);
    }
}

fn enter(
    state: &mut State,
    stack: &mut Vec<Frame>,
    call: Call,
    find: &mut dyn FnMut(&Called) -> Option<String>,
) {
    if call.repeats == 0 {
        return;
    }
    let Some(current) = stack.last() else { return };
    let here = Rc::clone(&current.source);
    let inside_file = match &call.program {
        Called::Number(n) => here.programs.get(n).copied(),
        Called::Name(_) => None,
    };
    let named = match &call.program {
        Called::Number(n) => format!("program {n}"),
        Called::Name(name) => format!("program <{name}>"),
    };
    let (source, start) = if let Some(line) = inside_file {
        (here, line)
    } else if let Some(text) = find(&call.program) {
        let source = Source::new(named, &text);
        let start = match call.program {
            Called::Number(n) => source.programs.get(&n).copied().unwrap_or(0),
            Called::Name(_) => 0,
        };
        (Rc::new(source), start)
    } else {
        state.lost(format!(
            "{named} is called and was not found beside this file"
        ));
        return;
    };
    let saved = call
        .arguments
        .as_ref()
        .map(|arguments| std::mem::replace(&mut state.variables.locals, arguments.clone()));
    stack.push(Frame {
        source,
        start,
        next: start,
        repeats: call.repeats - 1,
        saved,
        arguments: call.arguments.unwrap_or_default(),
        loops: BTreeMap::new(),
    });
}

/// `GOTO`: forward from here, then from the top of the program.
fn jump(state: &mut State, frame: &mut Frame, number: u32) {
    let code = &frame.source.code;
    let found = |line: &usize| label(&code[*line], 'N') == Some(number);
    match (frame.next..code.len())
        .find(found)
        .or_else(|| (frame.start..frame.next.min(code.len())).find(found))
    {
        Some(line) => frame.next = line,
        None => state.stop("a jump to a sequence number that is not there"),
    }
}

fn block(state: &mut State, frame: &mut Frame, at: usize, code: &str) -> Result<Then, Failure> {
    let mut code = code;
    if let Some(rest) = code.strip_prefix('/') {
        state.note("block delete (/) lines are drawn as if run", false);
        code = rest.trim_start_matches(|c: char| c.is_ascii_digit());
    }
    let code = body(code);
    if code.is_empty() || code == "%" {
        return Ok(Then::Continue);
    }
    // Output to a printer or file moves nothing.
    if ["POPEN", "PCLOS", "BPRNT", "DPRNT"]
        .iter()
        .any(|k| code.starts_with(k))
    {
        return Ok(Then::Continue);
    }
    statement(state, frame, at, code)
}

fn statement(state: &mut State, frame: &mut Frame, at: usize, code: &str) -> Result<Then, Failure> {
    const UNREADABLE: Failure = "a macro statement that could not be read";
    const HIDDEN: Failure = "a decision that depends on a value only the machine knows";
    let mut reader = Reader::new(code, &state.variables);
    if reader.take("IF") {
        let condition = reader.bracket()?;
        let rest = reader.rest;
        let holds = match condition {
            Value::Unknown => return Err(HIDDEN),
            Value::Null => false,
            Value::Num(v) => v.abs() > 0.5,
        };
        return if !holds {
            Ok(Then::Continue)
        } else if let Some(then) = rest.strip_prefix("THEN") {
            statement(state, frame, at, then)
        } else if rest.starts_with("GOTO") {
            statement(state, frame, at, rest)
        } else {
            Err(UNREADABLE)
        };
    }
    if reader.take("GOTO") {
        let Value::Num(n) = reader.word()? else {
            return Err(HIDDEN);
        };
        jump(state, frame, number_of(n).ok_or(UNREADABLE)?);
        return Ok(Then::Continue);
    }
    let condition = if reader.take("WHILE") {
        Some(reader.bracket()?)
    } else {
        None
    };
    if reader.take("DO") {
        let number: u32 = reader.rest.parse().map_err(|_| UNREADABLE)?;
        let holds = match condition {
            Some(Value::Unknown) => return Err(HIDDEN),
            Some(Value::Null) => false,
            Some(Value::Num(v)) => v.abs() > 0.5,
            None => true,
        };
        if holds {
            frame.loops.insert(number, at);
        } else {
            frame.loops.remove(&number);
            let end = format!("END{number}");
            let after = (frame.next..frame.source.code.len())
                .find(|i| body(&frame.source.code[*i]) == end)
                .ok_or("a loop with no END")?;
            frame.next = after + 1;
        }
        return Ok(Then::Continue);
    }
    if condition.is_some() {
        return Err(UNREADABLE);
    }
    if reader.take("END") {
        let number: u32 = reader.rest.parse().map_err(|_| UNREADABLE)?;
        frame.next = *frame.loops.get(&number).ok_or("an END with no loop")?;
        return Ok(Then::Continue);
    }
    if reader.take("#") {
        let Value::Num(n) = reader.word()? else {
            return Err(HIDDEN);
        };
        let number = number_of(n).ok_or(UNREADABLE)?;
        if !reader.take("=") {
            return Err(UNREADABLE);
        }
        let value = reader.comparison()?;
        if !reader.rest.is_empty() {
            return Err(UNREADABLE);
        }
        match number {
            3000 => return Err(ALARM),
            1..=33 | 100..=999 => state.variables.set(number, value),
            _ => state.note(
                "writing system variables (offsets, messages) is not followed",
                false,
            ),
        }
        return Ok(Then::Continue);
    }
    words(state, code)
}

/// A block of address words, perhaps calling or ending a program.
fn words(state: &mut State, code: &str) -> Result<Then, Failure> {
    let mut known: Vec<(char, f64)> = Vec::new();
    let mut unknown: Vec<char> = Vec::new();
    let mut name = None;
    let mut reader = Reader::new(code, &state.variables);
    while !reader.rest.is_empty() {
        if reader.take("<") {
            let (inside, rest) = reader.rest.split_once('>').ok_or("an unclosed <name>")?;
            name = Some(inside.to_owned());
            reader.rest = rest;
            continue;
        }
        if reader.rest.starts_with(',') {
            state.lost("corner chamfer and rounding (,C ,R) are not drawn yet");
            return Ok(Then::Continue);
        }
        let Some(letter) = reader.rest.chars().next().filter(char::is_ascii_uppercase) else {
            state.lost("a block that could not be read");
            return Ok(Then::Continue);
        };
        reader.rest = &reader.rest[1..];
        match reader.word() {
            Ok(Value::Num(v)) => known.push((letter, v)),
            Ok(Value::Unknown) => unknown.push(letter),
            Ok(Value::Null) => {}
            Err(why) => {
                state.lost(why);
                return Ok(Then::Continue);
            }
        }
    }
    if unknown.iter().any(|c| matches!(c, 'G' | 'M' | 'P' | 'L')) {
        return Err("a code or call number that only the machine knows");
    }
    let get = |letter: char| known.iter().rev().find(|w| w.0 == letter).map(|w| w.1);
    let has = |letter: char, code: i64| known.iter().any(|w| w.0 == letter && tenths(w.1) == code);
    let called = || {
        name.clone()
            .map(Called::Name)
            .or_else(|| get('P').and_then(number_of).map(Called::Number))
    };
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let repeats = get('L').map_or(1, |l| l.clamp(0.0, 100_000.0).round() as u32);
    if has('G', 650) {
        let Some(program) = called() else {
            state.lost("a macro call with no program");
            return Ok(Then::Continue);
        };
        let mut arguments = BTreeMap::new();
        for &(letter, value) in &known {
            if let Some(number) = argument(letter)
                && arguments.insert(number, Value::Num(value)).is_some()
            {
                state.note("a macro argument given twice: the last is used", true);
            }
        }
        for &letter in &unknown {
            if let Some(number) = argument(letter) {
                arguments.insert(number, Value::Unknown);
            }
        }
        return Ok(Then::Call(Call {
            program,
            repeats,
            arguments: Some(arguments),
        }));
    }
    if has('M', 990) {
        return Ok(Then::Return(get('P').and_then(number_of)));
    }
    if has('M', 980) {
        let Some(program) = called() else {
            state.lost("a subprogram call with no program");
            return Ok(Then::Continue);
        };
        return Ok(Then::Call(Call {
            program,
            repeats,
            arguments: None,
        }));
    }
    if name.is_some() {
        state.lost("a block that names a program in a way not followed yet");
        return Ok(Then::Continue);
    }
    state.run(&known, &unknown);
    Ok(if has('M', 20) || has('M', 300) {
        Then::End
    } else {
        Then::Continue
    })
}
