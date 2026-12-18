//! Project environment shared by new and restored agent terminals.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use portable_pty::CommandBuilder;
use serde::Deserialize;

use super::{SessionError, failure, find_path_executable};

type Environment = BTreeMap<OsString, OsString>;
type Changes = BTreeMap<String, Option<String>>;

const OUTPUT_LIMIT: usize = 1024 * 1024;
pub(super) fn resolve(
    directory: &Path,
    deadline: Instant,
) -> Result<Environment, SessionError> {
    resolve_with(directory, std::env::vars_os().collect(), deadline)
}

fn resolve_with(
    directory: &Path,
    mut env: Environment,
    deadline: Instant,
) -> Result<Environment, SessionError> {
    let direnv_enabled = !value(&env, "DIRENV_DISABLE")
        .is_some_and(|flag| flag == "1" || flag.eq_ignore_ascii_case("true"));
    let mut clean = env.clone();
    clean_activation(directory, &mut clean);
    let direnv = direnv_enabled
        .then(|| executable(&clean, "direnv"))
        .flatten();
    let use_direnv = if let Some(tool) = &direnv {
        let state = direnv_status(tool, directory, &clean, deadline)?;
        if let Some(file) = &state.found_rc
            && file.allowed != 0
        {
            return Err(SessionError::DirenvApproval {
                path: file.path.clone(),
            });
        }
        if state.loaded_rc.is_some()
            || value(&env, "DIRENV_DIFF").is_some_and(|diff| !diff.is_empty())
        {
            unload_direnv(tool, &mut env, deadline)?;
            clean_activation(directory, &mut env);
            clean = env;
        }
        state.found_rc.is_some()
    } else {
        false
    };
    let mut env = clean;
    if let Some(tool) = executable(&env, "mise") {
        let changes: Changes = decode(
            "mise",
            &run_tool(&tool, ToolCommand::MiseEnv, directory, &env, deadline)?,
        )?;
        apply_changes(&mut env, changes);
    }
    if let Some(tool) = direnv.filter(|_| use_direnv) {
        export_direnv(&tool, directory, &mut env, deadline)?;
    }
    if value(&env, "VIRTUAL_ENV").is_none() {
        let home =
            value(&env, if cfg!(windows) { "USERPROFILE" } else { "HOME" });
        let root = directory
            .ancestors()
            .take_while(|path| Some(path.as_os_str()) != home)
            .find_map(|parent| {
                let root = parent.join(".venv");
                (root.join("pyvenv.cfg").is_file() && venv_bin(&root).is_dir())
                    .then_some(root)
            });
        if let Some(root) = root {
            let bin = venv_bin(&root);
            let mut paths = paths(&env);
            paths.retain(|entry| *entry != bin);
            paths.insert(0, bin);
            update_path(&mut env, &paths);
            set(&mut env, "VIRTUAL_ENV", Some(root.into_os_string()));
        }
    }
    Ok(env)
}

fn direnv_status(
    tool: &Path,
    directory: &Path,
    env: &Environment,
    deadline: Instant,
) -> Result<DirenvState, SessionError> {
    let bytes =
        run_tool(tool, ToolCommand::DirenvStatus, directory, env, deadline)?;
    decode::<Status>("direnv", &bytes).map(|status| status.state)
}

fn unload_direnv(
    tool: &Path,
    env: &mut Environment,
    deadline: Instant,
) -> Result<(), SessionError> {
    // Checking a private, empty directory also rules out a config in its ancestors.
    let neutral =
        tempfile::tempdir().map_err(|error| failure("direnv", error))?;
    if direnv_status(tool, neutral.path(), env, deadline)?
        .found_rc
        .is_some()
    {
        return Err(failure(
            "direnv",
            "the temporary directory inherits direnv configuration and cannot unload the old project environment",
        ));
    }
    export_direnv(tool, neutral.path(), env, deadline)
}

fn export_direnv(
    tool: &Path,
    directory: &Path,
    env: &mut Environment,
    deadline: Instant,
) -> Result<(), SessionError> {
    let bytes =
        run_tool(tool, ToolCommand::DirenvExport, directory, env, deadline)?;
    // An unchanged environment can produce no output.
    if !bytes.is_empty() {
        let changes: Option<Changes> = decode("direnv", &bytes)?;
        apply_changes(env, changes.unwrap_or_default());
    }
    Ok(())
}

#[derive(Deserialize)]
struct Status {
    state: DirenvState,
}

#[derive(Deserialize)]
struct DirenvState {
    #[serde(rename = "foundRC")]
    found_rc: Option<DirenvFile>,
    #[serde(rename = "loadedRC")]
    loaded_rc: Option<DirenvFile>,
}

#[derive(Deserialize)]
struct DirenvFile {
    path: PathBuf,
    allowed: u8,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ToolCommand {
    MiseEnv,
    DirenvStatus,
    DirenvExport,
    #[cfg(windows)]
    CodexDaemonVersion,
}

#[cfg(windows)]
pub(super) fn codex_daemon_running(
    executable: &Path,
    directory: &Path,
    env: &Environment,
    deadline: Instant,
) -> bool {
    run_tool(
        executable,
        ToolCommand::CodexDaemonVersion,
        directory,
        env,
        deadline,
    )
    .ok()
    .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
    .is_some_and(|status| status["status"] == "running")
}

fn run_tool(
    tool: &Path,
    action: ToolCommand,
    directory: &Path,
    env: &Environment,
    deadline: Instant,
) -> Result<Vec<u8>, SessionError> {
    let (provider, args): (&str, &[&str]) = match action {
        ToolCommand::MiseEnv => ("mise", &["env", "--json"]),
        ToolCommand::DirenvStatus => ("direnv", &["status", "--json"]),
        ToolCommand::DirenvExport => ("direnv", &["export", "json"]),
        #[cfg(windows)]
        ToolCommand::CodexDaemonVersion => {
            ("codex", &["app-server", "daemon", "version"])
        }
    };
    if Instant::now() >= deadline {
        return Err(failure(provider, "project environment lookup timed out"));
    }
    let output =
        tempfile::tempfile().map_err(|error| failure(provider, error))?;
    let mut command = tool_command(tool, action, args, env);
    command
        .current_dir(directory)
        .stdin(Stdio::null())
        .stdout(Stdio::from(
            output
                .try_clone()
                .map_err(|error| failure(provider, error))?,
        ))
        .stderr(Stdio::null());
    let mut child =
        command.spawn().map_err(|error| failure(provider, error))?;
    let status = loop {
        let error = match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None)
                if output
                    .metadata()
                    .is_ok_and(|info| info.len() > OUTPUT_LIMIT as u64) =>
            {
                failure(provider, "project environment output exceeds one MiB")
            }
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
                continue;
            }
            Ok(None) => {
                failure(provider, "project environment lookup timed out")
            }
            Err(error) => failure(provider, error),
        };
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    };
    if !status.success() {
        #[cfg(windows)]
        if action == ToolCommand::CodexDaemonVersion {
            return Err(failure(provider, "could not read the daemon status"));
        }
        let advice = if action == ToolCommand::MiseEnv {
            "Run `mise trust --show` in a project shell to check configuration approval."
        } else {
            "Run `direnv status` in a project shell to check its configuration."
        };
        return Err(failure(
            provider,
            format!("could not load the project environment. {advice}"),
        ));
    }
    let mut output = output;
    output
        .seek(SeekFrom::Start(0))
        .map_err(|error| failure(provider, error))?;
    let mut bytes = Vec::new();
    output
        .take((OUTPUT_LIMIT + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|error| failure(provider, error))?;
    if bytes.len() > OUTPUT_LIMIT {
        return Err(failure(
            provider,
            "project environment output exceeds one MiB",
        ));
    }
    Ok(bytes)
}

fn tool_command(
    tool: &Path,
    action: ToolCommand,
    args: &[&str],
    env: &Environment,
) -> Command {
    let mut command = Command::new(tool);
    command.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        if action == ToolCommand::CodexDaemonVersion
            && super::windows_agent_needs_powershell(tool)
        {
            let mut powershell = Command::new("powershell.exe");
            powershell
                .args([
                    "-NoLogo", "-NoProfile", "-NonInteractive", "-Command",
                    "& $env:KEYBRED_AGENT_PATH app-server daemon version; exit $LASTEXITCODE",
                ])
                .creation_flags(0x0800_0000)
                .env_clear()
                .envs(env)
                .env("KEYBRED_AGENT_PATH", tool);
            return powershell;
        }
        command.creation_flags(0x0800_0000);
    }
    command.env_clear().envs(env);
    if action == ToolCommand::MiseEnv {
        command.env("MISE_AUTO_INSTALL", "0").env("MISE_YES", "0");
    }
    command
}

fn decode<T: serde::de::DeserializeOwned>(
    provider: &'static str,
    bytes: &[u8],
) -> Result<T, SessionError> {
    serde_json::from_slice(bytes)
        .map_err(|_| failure(provider, "invalid project environment output"))
}

pub(super) fn configure(command: &mut CommandBuilder, env: &Environment) {
    command.env_clear();
    for (key, value) in env {
        command.env(key, value);
    }
}

pub(super) fn agent(env: &Environment, name: &str) -> Option<PathBuf> {
    let extensions: &[_] = if cfg!(windows) {
        &["exe", "com", "cmd", "bat", "ps1"]
    } else {
        &[""]
    };
    find_path_executable(value(env, "PATH")?, name, extensions)
}

fn executable(env: &Environment, name: &str) -> Option<PathBuf> {
    let extensions: &[_] = if cfg!(windows) { &["exe"] } else { &[""] };
    find_path_executable(value(env, "PATH")?, name, extensions)
}

fn venv_bin(root: &Path) -> PathBuf {
    root.join(if cfg!(windows) { "Scripts" } else { "bin" })
}

fn clean_activation(directory: &Path, env: &mut Environment) {
    let mut path = paths(env);
    for name in ["VIRTUAL_ENV", "CONDA_PREFIX"] {
        let Some(root) = value(env, name).map(PathBuf::from) else {
            continue;
        };
        let project_matches = root.parent().is_some_and(|parent| {
            directory == parent
                || (directory.starts_with(parent)
                    && root
                        .file_name()
                        .is_some_and(|name| name == ".venv" || name == "venv"))
        });
        if !root.is_absolute() || !project_matches {
            if root.is_absolute() && root.parent().is_some() {
                path.retain(|entry| !entry.starts_with(&root));
            }
            set(env, name, None);
            if name == "CONDA_PREFIX" {
                for key in [
                    "CONDA_DEFAULT_ENV",
                    "CONDA_SHLVL",
                    "CONDA_PROMPT_MODIFIER",
                ] {
                    set(env, key, None);
                }
            }
        }
    }
    if path != paths(env) {
        update_path(env, &path);
    }
}

fn paths(env: &Environment) -> Vec<PathBuf> {
    value(env, "PATH")
        .into_iter()
        .flat_map(std::env::split_paths)
        .collect()
}

fn update_path(env: &mut Environment, path: &[PathBuf]) {
    if let Ok(path) = std::env::join_paths(path) {
        set(env, "PATH", Some(path));
    }
}

fn apply_changes(env: &mut Environment, changes: Changes) {
    for (key, value) in changes {
        if !key.is_empty()
            && !key.contains(['=', '\0'])
            && !value.as_ref().is_some_and(|value| value.contains('\0'))
        {
            set(env, &key, value.map(OsString::from));
        }
    }
}

fn value<'a>(env: &'a Environment, key: &str) -> Option<&'a OsStr> {
    if cfg!(windows) {
        env.iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(key))
            .map(|(_, value)| value.as_os_str())
    } else {
        env.get(OsStr::new(key)).map(OsString::as_os_str)
    }
}

fn set(env: &mut Environment, key: &str, value: Option<OsString>) {
    if cfg!(windows) {
        env.retain(|name, _| !name.eq_ignore_ascii_case(key));
    } else {
        env.remove(OsStr::new(key));
    }
    if let Some(value) = value {
        env.insert(key.into(), value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn deadline() -> Instant {
        Instant::now() + Duration::from_secs(8)
    }

    #[test]
    fn sibling_virtual_environment_is_not_kept() {
        let temp = tempfile::tempdir().unwrap();
        let directory = temp.path().join("beta");
        let foreign = temp.path().join("alpha-venv");
        let mut env = Environment::new();
        set(
            &mut env,
            "VIRTUAL_ENV",
            Some(foreign.clone().into_os_string()),
        );
        update_path(&mut env, &[venv_bin(&foreign)]);
        let env = resolve_with(&directory, env, deadline()).unwrap();
        assert!(value(&env, "VIRTUAL_ENV").is_none());
        assert!(!paths(&env).contains(&venv_bin(&foreign)));
    }

    #[cfg(unix)]
    #[test]
    fn direnv_lookup_skips_the_foreign_venv() {
        let temp = tempfile::tempdir().unwrap();
        let directory = temp.path().join("beta");
        let foreign = temp.path().join("alpha/.venv");
        let foreign_bin = venv_bin(&foreign);
        fs::create_dir_all(&directory).unwrap();
        fs::create_dir_all(&foreign_bin).unwrap();
        helper(&foreign_bin, "direnv", "exit 5");
        helper(
            temp.path(),
            "direnv",
            r#"printf '%s' '{"state":{"foundRC":null}}'"#,
        );
        let mut env = Environment::new();
        update_path(&mut env, &[foreign_bin, temp.path().to_owned()]);
        set(&mut env, "VIRTUAL_ENV", Some(foreign.into_os_string()));
        assert!(resolve_with(&directory, env, deadline()).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn disabled_direnv_does_not_block_an_agent() {
        let temp = tempfile::tempdir().unwrap();
        helper(temp.path(), "direnv", "exit 4");
        let mut env = Environment::new();
        update_path(&mut env, &[temp.path().to_owned()]);
        set(&mut env, "DIRENV_DISABLE", Some("TRUE".into()));
        assert!(resolve_with(temp.path(), env, deadline()).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn inherited_direnv_is_unloaded_before_mise() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("project");
        fs::create_dir(&folder).unwrap();
        helper(
            temp.path(),
            "direnv",
            r#"
          case "$1:$PWD" in
            status:*/project) printf '%s' '{"state":{"foundRC":null}}';;
            status:*) printf '%s' '{"state":{"foundRC":null}}';;
            export:*/project) exit 7;;
            export:*) printf '%s' '{"DIRENV_DIFF":null,"OLD_PROJECT":null}';;
          esac
        "#,
        );
        helper(
            temp.path(),
            "mise",
            r#"
          test -z "$OLD_PROJECT" && printf '%s' '{"MISE_FIXTURE":"ready"}'
        "#,
        );
        let mut env = Environment::new();
        update_path(&mut env, &[temp.path().to_owned()]);
        set(&mut env, "DIRENV_DIFF", Some("fixture".into()));
        set(&mut env, "OLD_PROJECT", Some("active".into()));
        let resolved = resolve_with(&folder, env, deadline()).unwrap();
        assert_eq!(value(&resolved, "MISE_FIXTURE"), Some(OsStr::new("ready")));
    }

    #[test]
    fn fallback_replaces_a_foreign_virtual_environment() {
        let temp = tempfile::tempdir().unwrap();
        let directory = temp.path().join("project");
        let venv = directory.join(".venv");
        let bin = venv_bin(&venv);
        fs::create_dir_all(&bin).unwrap();
        fs::write(venv.join("pyvenv.cfg"), "").unwrap();
        let old = temp.path().join("other/.venv");
        let base = temp.path().join("base");
        let mut env = Environment::new();
        set(&mut env, "VIRTUAL_ENV", Some(old.clone().into_os_string()));
        update_path(&mut env, &[venv_bin(&old), base.clone()]);
        let env = resolve_with(&directory, env, deadline()).unwrap();
        assert_eq!(value(&env, "VIRTUAL_ENV"), Some(venv.as_os_str()));
        assert_eq!(paths(&env), [bin, base]);
    }

    #[cfg(unix)]
    fn helper(directory: &Path, name: &str, body: &str) {
        use std::os::unix::fs::PermissionsExt as _;
        let script = directory.join(name);
        // Other tests may spawn while this script is being written.
        // Open the writable descriptor in the child so they cannot inherit it.
        let status = Command::new("/bin/sh")
            .args(["-c", r#"printf '%s\n' '#!/bin/sh' "$2" > "$1""#, "fixture"])
            .arg(&script)
            .arg(body)
            .status()
            .unwrap();
        assert!(status.success());
        fs::set_permissions(script, fs::Permissions::from_mode(0o700)).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn direnv_approval_is_checked_before_either_tool_loads_the_environment() {
        let temp = tempfile::tempdir().unwrap();
        let directory = temp.path();
        helper(directory, "mise", "printf 'mise ran' > ran; exit 1");
        helper(
            directory,
            "direnv",
            r#"
          case "$1" in
            status) printf '%s' '{"state":{"foundRC":{"path":"/project/.envrc","allowed":1},"loadedRC":null}}';;
            *) printf 'direnv ran' > ran; exit 1;;
          esac
        "#,
        );
        let mut env = Environment::new();
        update_path(&mut env, &[directory.to_owned()]);
        assert!(matches!(
            resolve_with(directory, env, deadline()),
            Err(SessionError::DirenvApproval { path }) if path == Path::new("/project/.envrc")
        ));
        assert!(!directory.join("ran").exists());
    }

    #[cfg(unix)]
    #[test]
    fn direnv_applies_after_mise_and_the_agent_uses_the_resulting_path() {
        let temp = tempfile::tempdir().unwrap();
        // The helper's shell derives PWD from the physical working directory.
        let directory = temp.path().canonicalize().unwrap();
        let bin = directory.join("project-bin");
        fs::create_dir(&bin).unwrap();
        helper(&bin, "codex", "exit 0");
        helper(
            &directory,
            "mise",
            r#"
            test "$1 $2" = 'env --json' && test "$MISE_AUTO_INSTALL" = 0 || exit 1
            printf '%s' '{"KEYBRED_FIXTURE_MISE":"seen","REMOVE_ME":"old"}'
        "#,
        );
        helper(
            &directory,
            "direnv",
            r#"
          case "$1" in
            status) printf '%s' '{"state":{"foundRC":{"path":"/project/.envrc","allowed":0}}}';;
            export)
              test "$KEYBRED_FIXTURE_MISE" = seen || exit 1
              printf '{"PATH":"%s/project-bin","REMOVE_ME":null}' "$PWD";;
          esac
        "#,
        );
        let mut env = Environment::new();
        update_path(&mut env, std::slice::from_ref(&directory));
        let env = resolve_with(&directory, env, deadline()).unwrap();
        assert_eq!(agent(&env, "codex"), Some(bin.join("codex")));
        assert!(value(&env, "REMOVE_ME").is_none());
        let mut command = CommandBuilder::new("codex");
        command.env("REMOVE_ME", "stale");
        configure(&mut command, &env);
        assert!(command.get_env("REMOVE_ME").is_none());
    }

    #[cfg(unix)]
    #[test]
    fn helper_capture_rejects_excess_output_and_an_expired_deadline() {
        let temp = tempfile::tempdir().unwrap();
        let directory = temp.path();
        let tool = directory.join("mise");
        let env = Environment::new();
        helper(directory, "mise", r#"printf "%1048577s" "" "#);
        assert!(
            run_tool(&tool, ToolCommand::MiseEnv, directory, &env, deadline())
                .unwrap_err()
                .to_string()
                .contains("exceeds one MiB")
        );
        helper(directory, "mise", "printf started > started");
        assert!(
            run_tool(
                &tool,
                ToolCommand::MiseEnv,
                directory,
                &env,
                Instant::now()
            )
            .unwrap_err()
            .to_string()
            .contains("timed out")
        );
        assert!(!directory.join("started").exists());
    }

    #[cfg(unix)]
    #[test]
    fn helpers_report_failures_and_accept_empty_direnv_exports() {
        let temp = tempfile::tempdir().unwrap();
        let directory = temp.path();
        let tool = directory.join("direnv");
        let env = Environment::new();
        helper(directory, "direnv", "exit 0");
        assert_eq!(
            run_tool(
                &tool,
                ToolCommand::DirenvExport,
                directory,
                &env,
                deadline()
            )
            .unwrap(),
            b"",
        );
        helper(directory, "direnv", "printf invalid");
        let bytes = run_tool(
            &tool,
            ToolCommand::DirenvStatus,
            directory,
            &env,
            deadline(),
        )
        .unwrap();
        assert!(
            decode::<Status>("direnv", &bytes)
                .err()
                .unwrap()
                .to_string()
                .contains("invalid project environment output")
        );
        helper(directory, "direnv", "exit 3");
        assert!(
            run_tool(
                &tool,
                ToolCommand::DirenvExport,
                directory,
                &env,
                deadline()
            )
            .unwrap_err()
            .to_string()
            .contains("could not load the project environment")
        );
    }
}
