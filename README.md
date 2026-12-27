# which-key.wayland

A keyboard shortcut panel for Wayland. Open it to see your shortcuts, then press a key to launch an app, run a command,
or open a group of shortcuts.

The panel works on Wayland desktops with layer-shell support. It takes inspiration from
[which-key.nvim](https://github.com/folke/which-key.nvim) and [Helix](https://helix-editor.com/).

## Installation

### Arch Linux (AUR)

Install [which-key-wayland](https://aur.archlinux.org/packages/which-key-wayland) from the AUR using `paru`.

```sh
paru -S which-key-wayland
```

### Nix Flake

#### Try with Nix :snowflake:

Open the panel without a separate installation.

```sh
nix run github:liuhq/which-key.wayland -- show
```

#### NixOS Installation

Add the package to your `flake.nix`. Replace `my-host` with your NixOS configuration name.

```nix
{
  inputs = {
    which-key-wayland.url = "github:liuhq/which-key.wayland";
  };

  outputs = { nixpkgs, which-key-wayland, ... }: {
    nixosConfigurations.my-host = nixpkgs.lib.nixosSystem {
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

See [Install with Cargo](#install-with-cargo) or [Build from Source](#build-from-source).

## Usage

Run `which-key-wayland show` to open the panel. The first run starts the app. Run `show` again to close the panel. To
choose which shortcuts appear, see [Configuration](#configuration).

```sh
which-key-wayland show     # open or close the panel
which-key-wayland show a   # open the group assigned to a, or close the panel
which-key-wayland reload   # reload the configuration
which-key-wayland quit     # stop the app
which-key-wayland --help   # list commands and options
```

To open a group directly, run `which-key-wayland show <key>` with the key from your configuration, such as `Ctrl+a`.
For other keys, the panel shows the full list.

### Open the Panel with a Shortcut

Set a keyboard shortcut that runs `which-key-wayland show`.

#### Niri

Add this shortcut inside the `binds` section of your Niri configuration, usually at `~/.config/niri/config.kdl`.

```kdl
Mod+Space { spawn "which-key-wayland" "show"; }
```

#### Hyprland

Add this to your Hyprland configuration, usually at `~/.config/hypr/hyprland.conf`.

```text
bind = $mainMod, Space, exec, which-key-wayland show
```

### Built-in Navigation

The panel reserves these keys for navigation and shows them at the bottom.

| Key      | What it does               |
|----------|----------------------------|
| `Esc`    | Go back or close the panel |
| `Ctrl+u` | Go to the previous page    |
| `Ctrl+d` | Go to the next page        |

## Configuration

Start with the [example configuration](./examples/config.kdl). Save a copy as `~/.config/which-key-wayland/config.kdl`
and edit the shortcuts, commands, or appearance settings. The file uses the [KDL](https://kdl.dev/) format.

### Choose a Different Configuration File

If you set `XDG_CONFIG_HOME`, save the file as `$XDG_CONFIG_HOME/which-key-wayland/config.kdl`. To use any other file,
set `WKW_CONFIG_FILE` to its path before starting the app. That setting takes priority.

The app uses its default settings if it cannot load the selected file.

### Configuration Options

#### `timeout`

Set how many milliseconds the panel waits after the last key press before hiding. The default is `2000` (two seconds).
Use `0` to turn off automatic hiding while idle.

#### `font` Block

Write font settings with a decimal point, such as `16.0`.

| Setting       | Default | What it changes |
|---------------|---------|-----------------|
| `size`        | `16.0`  | Text size       |
| `line-height` | `20.0`  | Line height     |

#### `color` Block

Use a hex color such as `"#D8DEE9"`. The short form `"#RGB"` also works. In `"#RRGGBBAA"`, the last two digits set
transparency. Colors are fully opaque by default, and the `#` is optional.

| Setting        | Default     | What it changes          |
|----------------|-------------|--------------------------|
| `fg-key`       | `"#D8DEE9"` | Key labels               |
| `fg-separator` | `"#4C566A"` | Separators               |
| `fg-action`    | `"#88C0D0"` | Command descriptions     |
| `fg-group`     | `"#5E81AC"` | Group descriptions       |
| `bg`           | `"#2E3440"` | Panel background         |

#### `layout` Block

Use whole numbers for these settings.

| Setting     | Default | What it changes                                                                |
|-------------|---------|--------------------------------------------------------------------------------|
| `width`     | `500`   | Panel width in pixels                                                          |
| `max-items` | `10`    | Maximum shortcuts per page                                                     |
| `padding`   | `4`     | Space inside the panel in pixels                                               |
| `radius`    | `0`     | How much the corners are rounded, in pixels                                    |
| `anchor`    | `2`     | Screen corner (`1` top right, `2` bottom right, `3` bottom left, `4` top left) |

##### `margin` Sub-block

Set the space around the panel in pixels. `top`, `right`, `bottom`, and `left` each default to `0`.

#### `bind` Block

Use `bind` to choose what each key does when the panel is open. You can use single keys like `a`, `F1`, and `Delete`,
or combinations like `Ctrl+c` and `Super+a`.

> [!NOTE]
> Letter case matters. Write `a` for the A key by itself and `A` for Shift+A. Use `Ctrl+c` for Ctrl and C, and `Ctrl+C`
> for Ctrl+Shift+C.

##### Supported Modifiers

| Modifier | Description                       |
|----------|-----------------------------------|
| `Super`  | Super key (Windows/Command key)   |
| `Shift`  | Shift key                         |
| `Ctrl`   | Ctrl key                          |
| `Alt`    | Alt key                           |

##### Commands and Groups

- Put commands inside a key's block to run them in the order listed.
- Put more keys inside a key's block to make a group. The panel shows a `+` before the group name. Put the group's
  commands on the keys inside that group.

##### Hiding Bindings

Set `hide=#true` to hide a shortcut and disable it in the panel. To show and enable the shortcut, leave `hide` out or
set it to `#false`.

When the panel is closed, `which-key-wayland show <key>` can open a hidden group from the main list. Shortcuts inside
that group follow their own `hide` settings.

```kdl
bind {
  a desc="Apps" hide=#true {
    t desc="Terminal" { spawn "foot"; }
  }
}
```

With this configuration, `which-key-wayland show a` opens the Apps group, where `t` launches the terminal.

##### Action Types

| Action                                     | What it does                          |
|--------------------------------------------|---------------------------------------|
| `spawn "program" "arg1" "arg2" ...`        | Start a program through systemd.      |
| `spawn-direct "program" "arg1" "arg2" ...` | Start a program directly.             |
| `sh "shell command"`                       | Run a shell command.                  |

`spawn` needs systemd 254 or newer and a running systemd user manager. Programs started this way use your systemd user
environment.

Shell commands use `sh` by default. To choose another shell, set `shell` to its name or full path.

```kdl
sh shell="bash" "foot --hold niri msg layers"
```

### Hot Reload

The configuration reloads automatically when you save the file.

You can also reload the configuration manually without opening the panel.

```sh
which-key-wayland reload
```

### Panel Borders and Shadows

The panel's layer name (namespace) is `wk_layer`. Use this name in your compositor's layer rules to add a border or
shadow where those effects are supported.

In Niri 25.02 or newer, add this rule to `~/.config/niri/config.kdl` to give the panel a shadow.

```kdl
layer-rule {
  match namespace="^wk_layer$"
  shadow {
    on
  }
}
```

See [Niri's layer shadow settings](https://niri-wm.github.io/niri/Configuration:-Layer-Rules.html#shadow).

## Development

### Build Requirements

Install a stable Rust toolchain (`rustc` and `cargo`), `pkg-config`, and the Wayland and libxkbcommon development
packages. On Ubuntu, the library packages are `libwayland-dev` and `libxkbcommon-dev`.

With Nix, run `nix develop` from the checkout to enter the project's development shell.

### Install with Cargo

With the build requirements installed, run this command.

```sh
cargo install which-key-wayland
```

### Build from Source

Clone the repository and build a release binary using the checked-in `Cargo.lock`.

```sh
git clone https://github.com/liuhq/which-key.wayland.git
cd which-key.wayland
cargo build --release --locked
./target/release/which-key-wayland --help
```

### Run the Checks

Run the tests, Clippy, and formatting checks from the repository root.

```sh
cargo test --workspace --all-targets --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo fmt --all -- --check
```

Run `rumdl check` to check the Markdown files.

### D-Bus Interface

The app exposes these methods on the D-Bus session bus.

- **Bus name:** `com.hrtius.WhichKey`
- **Interface name:** `com.hrtius.WhichKey`
- **Object path:** `/com/hrtius/WhichKey`

| Method    | Arguments      | Description                                         |
|-----------|----------------|-----------------------------------------------------|
| `Show`    | None           | Toggle panel visibility.                            |
| `ShowKey` | `key` (string) | Toggle the panel with a first-level group selected. |
| `Reload`  | None           | Reload the configuration.                           |
| `Quit`    | None           | Stop the daemon.                                    |

## License

[MIT](./LICENSE)
