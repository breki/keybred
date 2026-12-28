//! Recognize a small set of saved Codex scripts as data. Never run the
//! script or infer a terminal session from a number alone.

use std::collections::HashMap;

use super::{TerminalInteraction, batch::quoted, execution};

#[derive(Clone, Default)]
pub(super) struct Helpers {
    definitions: HashMap<String, Helper>,
}

#[derive(Clone)]
enum Helper {
    Run,
    Escalate(String),
    Launch { target: String, cmd: String },
    Poll,
}

pub(super) enum Invocation {
    Launch(String),
    Poll(TerminalInteraction),
}

impl Helpers {
    pub(super) fn observe(&mut self, input: &str) -> Option<Invocation> {
        let mut script = execution::script_body(input)?.trim();
        while let Some((name, body, rest)) = definition(script) {
            if self.definitions.len() >= 64 {
                self.definitions.clear();
            }
            if let Some(helper) = classify(body) {
                self.definitions.insert(name.into(), helper);
            } else {
                self.definitions.remove(name);
            }
            script = rest.trim_start();
        }
        if script.match_indices("store").any(|(index, _)| {
            script[index + "store".len()..]
                .trim_start()
                .starts_with('(')
        }) {
            self.definitions.clear();
            return None;
        }
        let (name, args) = invocation(script.strip_prefix("await ")?)?;
        match self.definitions.get(name)? {
            Helper::Poll => {
                let (id, wait) = args.split_once(',').unwrap_or((args, "0"));
                wait.trim().parse::<u64>().ok()?;
                Some(Invocation::Poll(TerminalInteraction {
                    session: id.trim().parse().ok()?,
                    sent_input: false,
                }))
            }
            Helper::Escalate(_) if self.has_runner(name) => {
                Some(Invocation::Launch(command(args)?))
            }
            Helper::Launch { target, cmd }
                if args.is_empty() && self.has_runner(target) =>
            {
                Some(Invocation::Launch(cmd.clone()))
            }
            _ => None,
        }
    }

    fn has_runner(&self, name: &str) -> bool {
        matches!(self.definitions.get(name), Some(Helper::Escalate(runner))
            if matches!(self.definitions.get(runner),Some(Helper::Run)))
    }
}

fn definition(script: &str) -> Option<(&str, &str, &str)> {
    let args = script
        .strip_prefix("store")?
        .trim_start()
        .strip_prefix('(')?;
    let (name, rest) = name(args.trim_start())?;
    let template = rest.trim_start().strip_prefix(',')?.trim_start();
    if !template.starts_with('`') {
        return None;
    }
    let tail = quoted(template, '`')?;
    let body = &template[1..template.len() - tail.len() - 1];
    let rest = tail
        .trim_start()
        .strip_prefix(')')?
        .trim_start_matches([' ', '\t']);
    let rest = if rest.is_empty() {
        rest
    } else {
        rest.strip_prefix([';', '\n'])?
    };
    Some((name, body, rest))
}

fn name(text: &str) -> Option<(&str, &str)> {
    let quote = text.chars().next()?;
    if !matches!(quote, '\'' | '"') {
        return None;
    }
    let (name, rest) = text[1..].split_once(quote)?;
    (!name.is_empty()
        && name.len() <= 64
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'))
    .then_some((name, rest))
}

fn invocation(script: &str) -> Option<(&str, &str)> {
    let script = script.strip_suffix(';').unwrap_or(script).trim_end();
    let (name, rest) = name(script.strip_prefix("eval(load(")?)?;
    Some((name, rest.strip_prefix("))(")?.strip_suffix(')')?.trim()))
}

fn classify(body: &str) -> Option<Helper> {
    if body.contains("${") || body.len() > super::PREVIEW_BYTES {
        return None;
    }
    if let Some(script) = body.strip_prefix("async()=>") {
        let (target, args) = invocation(script)?;
        // A template literal consumes one level of backslash escaping.
        return Some(Helper::Launch {
            target: target.into(),
            cmd: command(&args.replace("\\\\", "\\"))?,
        });
    }
    let body = body.replace('"', "'");
    if matches!(
        body.as_str(),
        "async(cmd,opts={})=>tools.exec_command({cmd,login:false,...opts})"
            | "async(cmd,extra={})=>tools.exec_command({cmd,login:false,...extra})"
    ) {
        return Some(Helper::Run);
    }
    if let Some(rest) = body.strip_prefix(
        "async(cmd,justification,extra={})=>{let r=await eval(load(",
    ) && let Some((runner, rest)) = name(rest)
        && rest
            == concat!(
                "))(cmd,{sandbox_permissions:'require_escalated',justification,...extra});",
                "text(r.session_id??r.output);if(r.exit_code)text(r.exit_code)}"
            )
    {
        return Some(Helper::Escalate(runner.into()));
    }
    if let Some((default, rest)) = body.strip_prefix("async(id,wait=")
        .and_then(|text| text.split_once(",max_output_tokens:"))
        && let Some(wait) = default.strip_suffix(
            ")=>text(await tools.write_stdin({session_id:id,chars:'',yield_time_ms:wait")
        && wait.parse::<u64>().is_ok()
        && rest.strip_suffix("}))")?.parse::<u64>().is_ok()
    {
        return Some(Helper::Poll);
    }
    None
}

fn command(args: &str) -> Option<String> {
    let mut strings =
        serde_json::Deserializer::from_str(args).into_iter::<String>();
    let cmd = strings.next()?.ok()?;
    let rest = args[strings.byte_offset()..]
        .trim_start()
        .strip_prefix(',')?
        .trim_start();
    let mut strings =
        serde_json::Deserializer::from_str(rest).into_iter::<String>();
    strings.next()?.ok()?;
    let options = rest[strings.byte_offset()..].trim();
    if !options.is_empty() {
        let fields = options
            .strip_prefix(',')?
            .trim()
            .strip_prefix('{')?
            .strip_suffix('}')?;
        for field in fields.split(',') {
            let (key, value) = field.split_once(':')?;
            if !matches!(key.trim(), "yield_time_ms" | "max_output_tokens") {
                return None;
            }
            value.trim().parse::<u64>().ok()?;
        }
    }
    (!cmd.trim().is_empty() && cmd.len() <= super::PREVIEW_BYTES).then_some(cmd)
}
