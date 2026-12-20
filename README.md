# which-key.wayland

A key-hint panel for Wayland, inspired by the Neovim plugin [which-key.nvim](https://github.com/folke/which-key.nvim)
and the [Helix](https://helix-editor.com/) editor style.

`which-key.wayland` displays a key-hint overlay on Wayland compositors that support the `wlr_layer_shell` protocol,
allowing you to navigate and execute commands via key sequences.

## Installation

### Archlinux (AUR)

AUR package: [which-key-wayland](https://aur.archlinux.org/packages/which-key-wayland)

```sh
paru -S which-key-wayland
```

### Nix Flake

#### :snowflake: Quick Try

If you have Nix installed or are using NixOS, you can view the CLI help:

```sh
nix run github:liuhq/which-key.wayland
```

#### NixOS Installation

Add it to your `flake.nix`:

```nix
{
  inputs = {
    which-key-wayland.url = "github:liuhq/which-key.wayland";
  };

  outputs = { self, nixpkgs, which-key-wayland, ... }@inputs: {
    nixosConfigurations.<your-host> = nixpkgs.lib.nixosSystem {
      modules = [
        ({ ... }: {
          environment.systemPackages = [
            which-key-wayland.packages.x86_64-linux.which-key-wayland
          ];
        })
      ];
    };
  };
}
```

### Cargo

Requirements:

- `libxkbcommon`, `wayland` (runtime and build dependencies)
- `pkg-config` (build tool)

```sh
cargo install which-key-wayland
```

### Build from Source

Build requirements:

- Rust toolchain (`rustc`, `cargo`)
- `libxkbcommon`, `wayland` (runtime and build dependencies)
- `pkg-config` (build tool)

```sh
# clone
git clone https://github.com/liuhq/which-key.wayland.git
cd which-key.wayland
# build
cargo build --release
# view CLI help
./target/release/which-key-wayland
```

## Usage

The program runs as a background daemon, communicating over the D-Bus session bus.

```sh
which-key-wayland         # display CLI help
which-key-wayland show    # start and show the panel, or toggle it if the daemon is running
which-key-wayland show a  # start and show the `a` group, or toggle it if the daemon is running
which-key-wayland reload  # force reload the configuration file
which-key-wayland quit    # quit the daemon
```

It is recommended to bind a hotkey to `which-key-wayland show` in your window manager/compositor. Both `show` and
`show <key>` automatically start the daemon if needed and open the panel.

When the daemon is already running, invoking `which-key-wayland show` or `which-key-wayland show <key>` toggles the
panel: a visible panel is hidden, and a hidden panel is shown.

`show <key>` accepts the same key syntax as the `bind` section, including combinations such as `Ctrl+a`. If the key is
not a first-level group, or does not exist in the current configuration, the panel falls back to the full bind list.

Examples:

**Niri** (`$XDG_CONFIG_HOME/niri/config.kdl`):

```kdl
binds {
    Mod+Space { spawn "which-key-wayland" "show"; }
}
```

**Hyprland** (`$XDG_CONFIG_HOME/hypr/hyprland.conf`):

```text
bind = $mainMod, Space, exec, which-key-wayland show
```

## Configuration

Configuration file uses the [KDL](https://kdl.dev/) format.

### Priority

Configuration files are read in the following order of priority:

1. Path specified by the `$WKW_CONFIG_FILE` environment variable
2. `$XDG_CONFIG_HOME/which-key-wayland/config.kdl`
3. `$HOME/.config/which-key-wayland/config.kdl` (fallback when `XDG_CONFIG_HOME` is not set)
4. If none of the above exist or parsing fails, defaults are used

### Configuration Example (and default values)

See [`examples/config.kdl`](./examples/config.kdl).

### Configuration Options

#### `timeout`

Time (in milliseconds) before the panel auto-hides when idle. Set to `0` to never auto-hide.

| Field     | Type    | Default | Description          |
|-----------|---------|---------|----------------------|
| `timeout` | integer | `2000`  | ms, `0` to disable   |

#### `font` Block

| Field         | Type  | Default | Description  |
|---------------|-------|---------|--------------|
| `size`        | float | `16.0`  | font size    |
| `line-height` | float | `20.0`  | line height  |

#### `color` Block

Color values support three hex formats: `"#RGB"`, `"#RRGGBB"`, `"#RRGGBBAA"` (`#`
optional). The last two digits represent transparency (alpha); omitted means fully opaque.

| Field          | Type   | Default     | Description                |
|----------------|--------|-------------|----------------------------|
| `fg-key`       | string | `"#D8DEE9"` | key text color             |
| `fg-separator` | string | `"#4C566A"` | separator color            |
| `fg-action`    | string | `"#88C0D0"` | `Action` description color |
| `fg-group`     | string | `"#5E81AC"` | `Group` description color  |
| `bg`           | string | `"#2E3440"` | background color           |

#### `layout` Block

| Field       | Type    | Default | Description                                                                   |
|-------------|---------|---------|-------------------------------------------------------------------------------|
| `width`     | integer | `500`   | panel width (pixels)                                                          |
| `max-items` | integer | `10`    | maximum items per page                                                        |
| `padding`   | integer | `4`     | padding (pixels)                                                              |
| `radius`    | integer | `0`     | corner radius (pixels)                                                        |
| `anchor`    | integer | `2`     | screen anchor: `1` top-right, `2` bottom-right, `3` bottom-left, `4` top-left |

##### `margin` Sub-block

| Field    | Type    | Default | Description    |
|----------|---------|---------|----------------|
| `top`    | integer | `0`     | top margin     |
| `right`  | integer | `0`     | right margin   |
| `bottom` | integer | `0`     | bottom margin  |
| `left`   | integer | `0`     | left margin    |

#### `bind` Block

Key binding configuration. Supports single keys (`a`, `F1`, `Delete`, etc.) and key combinations
(`Ctrl+C`, `Super+a`, etc.).

> [!NOTE]
> Keybindings are **case-sensitive**: pressing the `a` key matches `a` in the config, not `A`. For printable
> single-character keys, the `Shift` modifier is implicit — `Ctrl+c` in the config matches pressing the `c` key while
> holding `Ctrl`.

##### Supported Modifiers

| Modifier | Description                       |
|----------|-----------------------------------|
| `Super`  | Super key (Windows/Command key)   |
| `Shift`  | Shift key                         |
| `Ctrl`   | Ctrl key                          |
| `Alt`    | Alt key                           |

##### Binding Types

- **Action binding:** Define actions directly inside the key block; executed when pressed. Multiple actions within the
  same key block are executed in order as written.
- **Group binding:** Key block contains child key bindings instead of actions (if actions are present, actions binding
  is ignored). Pressing the key enters a sub-binding page. The group description is automatically prefixed with `+` to
  indicate it is a group.

##### Hiding Bindings

Set `hide=#true` on an action or group to hide its entry and skip the binding when matching key presses in the panel.
Bindings are visible and respond to their keys when `hide` is omitted or set to `#false`.

When the panel is closed, use `which-key-wayland show <key>` to open a hidden first-level group directly. Each child
binding uses its own `hide` setting.

```kdl
bind {
  a desc="Apps" hide=#true {
    t desc="Terminal" { spawn "foot"; }
  }
}
```

With this configuration, `which-key-wayland show a` opens the Apps group, where `t` launches the terminal.

##### Action Types

| Action                                     | Description                                                            |
|--------------------------------------------|------------------------------------------------------------------------|
| `spawn "program" "arg1" "arg2" ...`        | Launch a program as a transient user service via `systemd-run --user`. |
| `spawn-direct "program" "arg1" "arg2" ...` | Launch a program directly as a child process.                          |
| `sh "shell command"`                       | Execute a command through a shell.                                     |

`spawn` requires `systemd-run` from systemd 254 or newer and a running systemd user manager.
Applications launched by `spawn` use the user manager's environment.

The `sh` action runs the command with the selected shell's `-c` option. Set the optional `shell` string property to an
executable name on `PATH` or a path to the executable. If you omit `shell`, the action uses `sh`. A non-string value
also falls back to `sh`.

```kdl
sh shell="bash" "foot --hold niri msg layers"
```

### Hot Reload

The daemon watches the configuration file's directory with inotify and immediately reloads completed writes and atomic
file replacements. If inotify cannot be initialized, it falls back to checking the file's mtime before showing the
panel.

You can also force a reload of the configuration without showing the panel:

```sh
which-key-wayland reload
```

This sends a `Reload` command over D-Bus to the running daemon.

## Built-in Navigation

The following navigation hints are always shown at the bottom of the panel:

| Key      | Function              |
|----------|-----------------------|
| `Esc`    | go back / close panel |
| `Ctrl+u` | page up               |
| `Ctrl+d` | page down             |

> [!WARNING]
> `Esc`, `Ctrl+u`, `Ctrl+d` are currently hardcoded and cannot be changed via the configuration file. The config file's
> bind section skips binding these three keys.

## D-Bus Interface

The program communicates over the D-Bus session bus:

- **Interface name:** `com.hrtius.WhichKey`
- **Object path:** `/com/hrtius/WhichKey`

| Method    | Description                                        |
|-----------|----------------------------------------------------|
| `Show`    | toggle panel visibility                            |
| `ShowKey` | toggle the panel with a first-level group selected |
| `Reload`  | reload configuration                               |
| `Quit`    | quit the daemon                                    |

## License

[MIT](./LICENSE)
