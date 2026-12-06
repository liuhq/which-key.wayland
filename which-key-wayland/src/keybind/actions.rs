use std::fmt::Write as _;
use std::path::Path;
use std::process;
use std::process::Stdio;

use kdl::KdlNode;

const ACTION_NAMES: &[&str] = &["spawn", "spawn-direct", "sh"];

#[derive(Debug, Clone)]
pub enum Action {
    Spawn(Spawn),
    SpawnDirect(SpawnDirect),
    Sh(Sh),
}

impl Action {
    pub fn is_action(node: &KdlNode) -> bool {
        ACTION_NAMES.contains(&node.name().value())
    }

    pub fn run(&self) -> anyhow::Result<()> {
        log::debug!("run from {self:#?}",);
        match self {
            Action::Spawn(s) => s.run(),
            Action::SpawnDirect(s) => s.run(),
            Action::Sh(s) => s.run(),
        }
    }

    pub fn parse(node: &KdlNode) -> anyhow::Result<Self> {
        let args: Vec<_> = node
            .entries()
            .iter()
            .filter(|e| e.name().is_none())
            .filter_map(|e| e.value().as_string().map(String::from))
            .collect();

        let action_name = node.name().value();

        log::debug!("Parsing `{action_name}` action with positional arguments {args:?}");

        match action_name {
            "spawn" => {
                let mut args = args.into_iter();
                let Some(program) = args.next() else {
                    anyhow::bail!("`spawn` requires at least 1 argument");
                };
                let args = args.collect();
                Ok(Self::Spawn(Spawn::new(program, args)))
            }
            "spawn-direct" => {
                let mut args = args.into_iter();
                let Some(program) = args.next() else {
                    anyhow::bail!("`spawn-direct` requires at least 1 argument");
                };
                let args = args.collect();
                Ok(Self::SpawnDirect(SpawnDirect::new(program, args)))
            }
            "sh" => {
                let shell = node
                    .get("shell")
                    .and_then(|s| match s.as_string() {
                        Some(s) => Some(s),
                        None => {
                            log::error!("`sh` action expects a string for `shell`, got {s}. Falling back to `sh`",);
                            None
                        }
                    })
                    .unwrap_or("sh")
                    .to_string();
                let command = args.into_iter().collect();
                Ok(Self::Sh(Sh::new(shell, command)))
            }
            invalid => anyhow::bail!("Invalid action: {invalid}"),
        }
    }
}

trait Runnable {
    fn run(&self) -> anyhow::Result<()>;
}

#[derive(Debug, Clone)]
pub struct Spawn {
    program: String,
    args: Vec<String>,
}

impl Spawn {
    pub fn new(program: String, args: Vec<String>) -> Self {
        Self { program, args }
    }

    pub fn program(&self) -> &str {
        &self.program
    }

    pub fn args(&self) -> &[String] {
        &self.args
    }

    fn systemd_command(&self) -> process::Command {
        let program_basename = Path::new(self.program())
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("program");
        let id = uuid::Uuid::new_v4().simple();

        let unit_name = &format!(
            "--unit=app-whichkey-{}@{id}",
            escape_unit_basename(program_basename)
        );
        let description =
            &format!("--description={program_basename} (launched by Which-Key.Wayland)");

        let sd_args = vec![
            "--user",
            unit_name,
            description,
            "--slice=app.slice",
            "--service-type=exec",
            "--expand-environment=no",
            "--same-dir",
            // Keep the service running while any process remains in its cgroup.
            "--property=ExitType=cgroup",
            // Let surviving processes in the service continue after an OOM kill.
            "--property=OOMPolicy=continue",
        ];

        let mut command = std::process::Command::new("systemd-run");
        command
            .args(sd_args)
            .arg("--")
            .arg(self.program())
            .args(self.args())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        command
    }
}

impl Runnable for Spawn {
    fn run(&self) -> anyhow::Result<()> {
        let mut command = self.systemd_command();
        let program = self.program().to_owned();
        let (started_tx, started_rx) = std::sync::mpsc::sync_channel(1);

        std::thread::Builder::new().spawn(move || {
            let child = match command.spawn() {
                Ok(child) => child,
                Err(err) => {
                    let _ = started_tx.send(Err(err));
                    return;
                }
            };
            let _ = started_tx.send(Ok(()));

            match child.wait_with_output() {
                Ok(output) if !output.status.success() => log::error!(
                    "systemd-run failed for {} ({}) {}",
                    program,
                    output.status,
                    String::from_utf8_lossy(&output.stderr).trim()
                ),
                Err(err) => log::error!("Failed to wait for systemd-run for {}: {}", program, err),
                Ok(_) => {}
            }
        })?;

        started_rx.recv()??;

        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct SpawnDirect {
    program: String,
    args: Vec<String>,
}

impl SpawnDirect {
    pub fn new(program: String, args: Vec<String>) -> Self {
        Self { program, args }
    }

    pub fn program(&self) -> &str {
        &self.program
    }

    pub fn args(&self) -> &[String] {
        &self.args
    }
}

impl Runnable for SpawnDirect {
    fn run(&self) -> anyhow::Result<()> {
        process::Command::new(&self.program)
            .args(&self.args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;

        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct Sh {
    shell: String,
    command: String,
}

impl Sh {
    pub fn new(shell: String, command: String) -> Self {
        Self { shell, command }
    }

    pub fn shell(&self) -> &str {
        &self.shell
    }

    pub fn command(&self) -> &str {
        &self.command
    }
}

impl Runnable for Sh {
    fn run(&self) -> anyhow::Result<()> {
        process::Command::new(&self.shell)
            .arg("-c")
            .arg(&self.command)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;

        Ok(())
    }
}

#[inline]
fn escape_unit_basename(basename: &str) -> String {
    const MAX_BYTES: usize = 255 - "app-whichkey-".len() - 1 - 32 - ".service".len();
    let mut escaped = String::new();

    for (i, ch) in basename.char_indices() {
        let literal =
            ch.is_ascii_alphanumeric() || matches!(ch, ':' | '_') || (ch == '.' && i != 0);

        let width = if literal { 1 } else { 4 * ch.len_utf8() };
        if escaped.len() + width > MAX_BYTES {
            break;
        }

        if literal {
            escaped.push(ch);
        } else {
            let mut utf8 = [0; 4];
            for byte in ch.encode_utf8(&mut utf8).bytes() {
                write!(&mut escaped, "\\x{byte:02x}").unwrap();
            }
        }
    }

    escaped
}

#[cfg(test)]
mod tests {
    use super::*;
    use kdl::{KdlDocument, KdlNode};

    fn parse_kdl_nodes(source: &str) -> Vec<KdlNode> {
        let doc: KdlDocument = source.parse().unwrap();
        doc.nodes().to_vec()
    }

    fn first_node(source: &str) -> KdlNode {
        parse_kdl_nodes(source).into_iter().next().unwrap()
    }

    #[test]
    fn is_action_true_for_spawn_direct() {
        let node = first_node("spawn-direct \"firefox\"");
        assert!(Action::is_action(&node));
    }

    #[test]
    fn is_action_true_for_sh() {
        let node = first_node("sh \"echo hello\"");
        assert!(Action::is_action(&node));
    }

    #[test]
    fn is_action_false_for_unknown() {
        let node = first_node("unknown \"foo\"");
        assert!(!Action::is_action(&node));
    }

    #[test]
    fn is_action_false_for_empty_name() {
        let node = first_node("exec \"foo\"");
        assert!(!Action::is_action(&node));
    }

    #[test]
    fn spawn_builds_systemd_command_from_kdl() {
        let node = first_node(
            r#"spawn "/bin/google-chrome" "--profile-directory=Profile 1" "" "${HOME}""#,
        );
        assert!(Action::is_action(&node));
        let Action::Spawn(spawn) = Action::parse(&node).unwrap() else {
            panic!("expected a spawn action");
        };

        let command = spawn.systemd_command();
        assert_eq!(command.get_program(), "systemd-run");
        let args: Vec<_> = command
            .get_args()
            .map(|arg| arg.to_str().unwrap())
            .collect();
        let separator = args.iter().position(|&arg| arg == "--").unwrap();
        let options = &args[..separator];
        for option in [
            "--user",
            "--slice=app.slice",
            "--service-type=exec",
            "--expand-environment=no",
            "--same-dir",
            "--property=ExitType=cgroup",
            "--property=OOMPolicy=continue",
            "--description=google-chrome (launched by Which-Key.Wayland)",
        ] {
            assert!(options.contains(&option), "missing option {option}");
        }
        assert_eq!(
            &args[separator + 1..],
            &[
                "/bin/google-chrome",
                "--profile-directory=Profile 1",
                "",
                "${HOME}"
            ]
        );

        let unit = options
            .iter()
            .find(|arg| arg.starts_with("--unit="))
            .unwrap();
        let instance = unit
            .strip_prefix(r"--unit=app-whichkey-google\x2dchrome@")
            .unwrap();
        assert_eq!(instance.len(), 32);
        assert_eq!(
            uuid::Uuid::parse_str(instance).unwrap().get_version_num(),
            4
        );
        assert!(!spawn.systemd_command().get_args().any(|arg| arg == *unit));
    }

    #[test]
    fn parse_spawn_requires_program() {
        let error = Action::parse(&first_node("spawn")).unwrap_err();
        assert_eq!(error.to_string(), "`spawn` requires at least 1 argument");
    }

    #[test]
    fn escape_unit_basename_escapes_special_characters() {
        assert_eq!(
            escape_unit_basename(r".my-@ 界\app"),
            r"\x2emy\x2d\x40\x20\xe7\x95\x8c\x5capp"
        );
    }

    #[test]
    fn escape_unit_basename_respects_byte_limit() {
        assert_eq!(escape_unit_basename(&"a".repeat(210)), "a".repeat(201));

        let prefix = "a".repeat(189);
        assert_eq!(
            escape_unit_basename(&format!("{prefix}界x")),
            format!(r"{prefix}\xe7\x95\x8c")
        );

        let prefix = "a".repeat(190);
        assert_eq!(escape_unit_basename(&format!("{prefix}界")), prefix);
    }

    #[test]
    fn parse_spawn_direct_single_arg() {
        let node = first_node("spawn-direct \"firefox\"");
        let action = Action::parse(&node).unwrap();
        match action {
            Action::SpawnDirect(s) => {
                assert_eq!(s.program(), "firefox");
                assert!(s.args().is_empty());
            }
            _ => panic!("expected a spawn-direct action"),
        }
    }

    #[test]
    fn parse_spawn_direct_multiple_args() {
        let node = first_node("spawn-direct \"firefox\" \"--new-window\" \"https://example.com\"");
        let action = Action::parse(&node).unwrap();
        match action {
            Action::SpawnDirect(s) => {
                assert_eq!(s.program(), "firefox");
                assert_eq!(s.args(), &["--new-window", "https://example.com"]);
            }
            _ => panic!("expected a spawn-direct action"),
        }
    }

    #[test]
    fn parse_spawn_direct_no_args_error() {
        let error = Action::parse(&first_node("spawn-direct")).unwrap_err();
        assert_eq!(
            error.to_string(),
            "`spawn-direct` requires at least 1 argument"
        );
    }

    #[test]
    fn parse_sh_single_arg() {
        let node = first_node("sh \"echo hello\"");
        let action = Action::parse(&node).unwrap();
        match action {
            Action::Sh(s) => {
                assert_eq!(s.shell(), "sh");
                assert_eq!(s.command(), "echo hello");
            }
            _ => panic!("Expected Sh action"),
        }
    }

    #[test]
    fn parse_sh_explicit_shell_preserves_path() {
        let node = first_node(r#"sh shell="/opt/My Tools/bin/bash" "echo hello""#);
        let Action::Sh(action) = Action::parse(&node).unwrap() else {
            panic!("expected a sh action");
        };

        assert_eq!(action.shell(), "/opt/My Tools/bin/bash");
        assert_eq!(action.command(), "echo hello");
    }

    #[test]
    fn parse_sh_invalid_shell_falls_back_to_sh() {
        let node = first_node(r#"sh shell=123 "echo hello""#);
        let Action::Sh(action) = Action::parse(&node).unwrap() else {
            panic!("expected a sh action");
        };

        assert_eq!(action.shell(), "sh");
        assert_eq!(action.command(), "echo hello");
    }

    #[test]
    fn parse_sh_multiple_args_joined() {
        let node = first_node("sh \"echo\" \"hello\" \"world\"");
        let action = Action::parse(&node).unwrap();
        match action {
            Action::Sh(s) => {
                assert_eq!(s.shell(), "sh");
                assert_eq!(s.command(), "echohelloworld");
            }
            _ => panic!("Expected Sh action"),
        }
    }

    #[test]
    fn parse_sh_no_args() {
        let node = first_node("sh");
        let action = Action::parse(&node).unwrap();
        match action {
            Action::Sh(s) => {
                assert_eq!(s.shell(), "sh");
                assert_eq!(s.command(), "");
            }
            _ => panic!("Expected Sh action"),
        }
    }

    #[test]
    fn parse_unknown_action_name_error() {
        let node = first_node("unknown \"arg\"");
        let result = Action::parse(&node);
        assert!(result.is_err());
    }

    #[test]
    fn spawn_direct_new_constructor() {
        let s = SpawnDirect::new("firefox".into(), vec!["--new-window".into()]);
        assert_eq!(s.program(), "firefox");
        assert_eq!(s.args(), &["--new-window"]);
    }

    #[test]
    fn sh_new_constructor() {
        let s = Sh::new("bash".into(), "echo hello".into());
        assert_eq!(s.shell(), "bash");
        assert_eq!(s.command(), "echo hello");
    }

    #[test]
    fn spawn_direct_run_reports_missing_program() {
        let s = SpawnDirect::new(
            "/definitely/missing/which-key-test-program".to_string(),
            Vec::new(),
        );
        assert!(s.run().is_err());
    }

    #[test]
    fn shell_run_reports_missing_shell() {
        let s = Sh::new(
            "/definitely/missing/which-key-test-shell".to_string(),
            "true".to_string(),
        );
        assert!(s.run().is_err());
    }

    #[test]
    fn action_run_dispatches_to_spawn_direct() {
        let action = Action::SpawnDirect(SpawnDirect::new(
            "sh".to_string(),
            vec!["-c".to_string(), "true".to_string()],
        ));
        assert!(action.run().is_ok());
    }

    #[test]
    fn action_run_dispatches_to_shell() {
        let action = Action::Sh(Sh::new("/bin/sh".to_string(), "true".to_string()));
        assert!(action.run().is_ok());
    }
}
