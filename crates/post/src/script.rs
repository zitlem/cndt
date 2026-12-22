// SPDX-License-Identifier: AGPL-3.0-or-later
//! The post script hook (decision 0037): a sandboxed Rhai script that may
//! rewrite the text of each block the engine is about to write, and add
//! header comments. It cannot add, remove or reorder blocks, and never sees
//! the program or the model.

use rhai::{AST, Array, CallFnOptions, Dynamic, Engine, EvalAltResult, FuncArgs, Scope};

/// The longest script, in bytes.
const MAX_SCRIPT: usize = 64 * 1024;
/// The most operations one call may run.
const MAX_OPERATIONS: u64 = 10_000;
/// The longest string a script may build, which also bounds a block.
const MAX_STRING: usize = 1024;
/// The largest array or map a script may build.
const MAX_ITEMS: usize = 256;
/// The deepest nesting of function calls.
const MAX_CALLS: usize = 16;

/// A compiled script.
pub(crate) struct Script {
    engine: Engine,
    ast: AST,
}

impl Script {
    /// Compiles a script and checks that it defines a hook.
    pub(crate) fn compile(source: &str) -> Result<Self, String> {
        if source.len() > MAX_SCRIPT {
            return Err(format!("longer than {MAX_SCRIPT} bytes"));
        }
        // Rhai seeds its hashing at build time; fix it so every build
        // behaves alike (rule 9). Only the first call takes effect.
        let _ = rhai::config::hashing::set_hashing_seed(Some([1, 2, 3, 4]));
        let mut engine = Engine::new();
        engine.set_max_operations(MAX_OPERATIONS);
        engine.set_max_call_levels(MAX_CALLS);
        engine.set_max_expr_depths(32, 16);
        engine.set_max_string_size(MAX_STRING);
        engine.set_max_array_size(MAX_ITEMS);
        engine.set_max_map_size(MAX_ITEMS);
        engine.disable_symbol("eval");
        engine.on_print(|_| {});
        engine.on_debug(|_, _, _| {});
        // The standard package has a `sleep`; a post has no use for one.
        engine.register_fn("sleep", |_: i64| -> Result<(), Box<EvalAltResult>> {
            Err("sleep is not available to a post script".into())
        });
        let ast = engine.compile(source).map_err(|error| error.to_string())?;
        let script = Self { engine, ast };
        if !script.has("block", 1) && !script.has("header", 0) {
            return Err(String::from(
                "defines neither fn block(line) nor fn header()",
            ));
        }
        Ok(script)
    }

    fn has(&self, name: &str, params: usize) -> bool {
        self.ast
            .iter_functions()
            .any(|f| f.name == name && f.params.len() == params)
    }

    fn call(&self, name: &str, args: impl FuncArgs) -> Result<Dynamic, String> {
        // Only the function runs, never the script's top-level statements.
        let options = CallFnOptions::new().eval_ast(false);
        self.engine
            .call_fn_with_options(options, &mut Scope::new(), &self.ast, name, args)
            .map_err(|error| error.to_string())
    }

    /// The block to write in place of `line`.
    pub(crate) fn block(&self, line: &str) -> Result<String, String> {
        if !self.has("block", 1) {
            return Ok(line.to_owned());
        }
        let text = self.call("block", (line.to_owned(),))?;
        single_line("block", text)
    }

    /// Comment lines to add after the safety header.
    pub(crate) fn header(&self) -> Result<Vec<String>, String> {
        if !self.has("header", 0) {
            return Ok(Vec::new());
        }
        let lines = self
            .call("header", ())?
            .try_cast::<Array>()
            .ok_or_else(|| String::from("header() must return an array of strings"))?;
        lines
            .into_iter()
            .map(|line| single_line("header", line))
            .collect()
    }
}

/// A script's answer as exactly one non-empty line.
fn single_line(hook: &str, value: Dynamic) -> Result<String, String> {
    let text = value
        .into_string()
        .map_err(|kind| format!("{hook} must return a string, not {kind}"))?;
    if text.trim().is_empty() {
        return Err(format!(
            "{hook} returned an empty line: a block cannot be removed"
        ));
    }
    if text.chars().any(char::is_control) {
        return Err(format!(
            "{hook} returned more than one line: blocks cannot be added"
        ));
    }
    Ok(text)
}
