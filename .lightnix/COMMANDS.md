# lnix commands

Written by lnix 0.1.0 from its own help, which `lnix <command> --help` prints too. AGENTS.md next to this file explains LightNix.

## `lnix init`

```text
Set up a NixOS configuration directory (/etc/nixos) for LightNix, with `--user` your home-manager configuration, or with `--project` a development shell in the working directory. Where there is no configuration yet (installing NixOS: `lnix init --root /mnt`), a new one is written with its settings in lightnix.toml

Usage: lnix init [OPTIONS]

Options:
      --dir <DIR>
          The directory of lightnix.toml: a NixOS configuration or a project. Default: the nearest one above the working directory (unless run with sudo), else /etc/nixos
          
          [env: LNIX_DIR=]

      --system
          The NixOS configuration in /etc/nixos, even inside a project

      --user
          Your home-manager configuration (~/.config/home-manager)

      --nixpkgs <NIXPKGS>
          Evaluate with this nixpkgs instead of the one pinned in lnix.lock or flake.lock

      --project
          Set up a development shell for the project in the working directory (or --dir) instead

      --channel <CHANNEL>
          Pin the latest revision of this channel (e.g. nixos-unstable) instead of the nixpkgs the system uses today

      --rev <REV>
          Pin this nixpkgs git revision

      --primary-user <PRIMARY_USER>
          The main user of the machine (default: the user running sudo)

      --lnix-from <FLAKE>
          The flake lnix installs itself from into the system, so that `lnix update` updates it (default: github:LightNixOrg/LightNix; a directory works too)

      --no-lnix
          Do not install lnix itself into the system

      --no-flake
          With --project: do not write a flake.nix for `nix develop` (the shell is still there for nix-shell and `lnix develop`)

  -y, --yes
          Do not ask for confirmation

      --root <ROOT>
          Where the new system is mounted, when installing NixOS: its configuration goes to <ROOT>/etc/nixos
          
          [default: /]

      --hostname <HOSTNAME>
          For a new configuration: the host name (default: nixos)

      --timezone <TIMEZONE>
          For a new configuration: the time zone, e.g. Asia/Tokyo (default: that of the running system)

      --locale <LOCALE>
          For a new configuration: the locale (default: en_US.UTF-8)

      --keymap <KEYMAP>
          For a new configuration: the console keyboard layout (default: us)

      --message-format <MESSAGE_FORMAT>
          How to print errors and warnings: for people, or as JSON lines on stdout (other output then goes to stderr)
          
          [default: human]
          [possible values: human, json]

  -h, --help
          Print help
```

## `lnix install`

```text
Install packages: add them to lightnix.toml and rebuild

Usage: lnix install [OPTIONS] <PACKAGES>...

Arguments:
  <PACKAGES>...
          Attribute paths in nixpkgs, optionally at a version: `nodejs@22` is the newest 22.x, `nodejs@20.15.1` that release, from an older nixpkgs if need be (found with nixhub.io, pinned in lnix.lock). Or flakes, installed as a whole with the modules they come with and their recipe: `github:bea4dev/ShojiWM`, `owner/repo`, a URL or a directory (`lnix remove shojiwm` removes it again)

Options:
      --with <NAME=VALUE>
          An argument of the package's `.override`, e.g. `--with variant=mocha --with accents='["blue"]'` (one package only)

      --no-recipe
          Install the packages as they are, without the recipe that would set them up

      --dir <DIR>
          The directory of lightnix.toml: a NixOS configuration or a project. Default: the nearest one above the working directory (unless run with sudo), else /etc/nixos
          
          [env: LNIX_DIR=]

      --system
          The NixOS configuration in /etc/nixos, even inside a project

      --user
          Your home-manager configuration (~/.config/home-manager)

      --nixpkgs <NIXPKGS>
          Evaluate with this nixpkgs instead of the one pinned in lnix.lock or flake.lock

      --no-rebuild
          Only edit lightnix.toml

      --action <ACTION>
          What to do with the new configuration

          Possible values:
          - switch:    Build, activate and make it the boot default (nixos-rebuild switch)
          - boot:      Build and make it the boot default
          - test:      Build and activate, but do not make it the boot default
          - build:     Only build
          - dry-build: Show what would be built
          - check:     Only evaluate; needs neither root nor NixOS
          
          [default: switch]

  -y, --yes
          

      --message-format <MESSAGE_FORMAT>
          How to print errors and warnings: for people, or as JSON lines on stdout (other output then goes to stderr)
          
          [default: human]
          [possible values: human, json]

  -h, --help
          Print help (see a summary with '-h')
```

## `lnix remove`

```text
Remove packages from lightnix.toml and rebuild

Usage: lnix remove [OPTIONS] <PACKAGES>...

Arguments:
  <PACKAGES>...
          `nodejs` removes `nodejs@22` too; a flake installed as a whole goes by its name (`shojiwm`) or URL, and its input with it

Options:
      --dir <DIR>
          The directory of lightnix.toml: a NixOS configuration or a project. Default: the nearest one above the working directory (unless run with sudo), else /etc/nixos
          
          [env: LNIX_DIR=]

      --system
          The NixOS configuration in /etc/nixos, even inside a project

      --user
          Your home-manager configuration (~/.config/home-manager)

      --nixpkgs <NIXPKGS>
          Evaluate with this nixpkgs instead of the one pinned in lnix.lock or flake.lock

      --no-rebuild
          Only edit lightnix.toml

      --action <ACTION>
          What to do with the new configuration

          Possible values:
          - switch:    Build, activate and make it the boot default (nixos-rebuild switch)
          - boot:      Build and make it the boot default
          - test:      Build and activate, but do not make it the boot default
          - build:     Only build
          - dry-build: Show what would be built
          - check:     Only evaluate; needs neither root nor NixOS
          
          [default: switch]

  -y, --yes
          

      --message-format <MESSAGE_FORMAT>
          How to print errors and warnings: for people, or as JSON lines on stdout (other output then goes to stderr)
          
          [default: human]
          [possible values: human, json]

  -h, --help
          Print help (see a summary with '-h')
```

## `lnix list`

```text
List the packages lightnix.toml installs

Usage: lnix list [OPTIONS]

Options:
      --json
          Print the packages as a JSON array

      --dir <DIR>
          The directory of lightnix.toml: a NixOS configuration or a project. Default: the nearest one above the working directory (unless run with sudo), else /etc/nixos
          
          [env: LNIX_DIR=]

      --system
          The NixOS configuration in /etc/nixos, even inside a project

      --user
          Your home-manager configuration (~/.config/home-manager)

      --nixpkgs <NIXPKGS>
          Evaluate with this nixpkgs instead of the one pinned in lnix.lock or flake.lock

      --message-format <MESSAGE_FORMAT>
          How to print errors and warnings: for people, or as JSON lines on stdout (other output then goes to stderr)
          
          [default: human]
          [possible values: human, json]

  -h, --help
          Print help
```

## `lnix info`

```text
Show what nixpkgs says about packages, and how lnix installs them

Usage: lnix info [OPTIONS] <PACKAGES>...

Arguments:
  <PACKAGES>...
          Attribute paths in nixpkgs

Options:
      --dir <DIR>
          The directory of lightnix.toml: a NixOS configuration or a project. Default: the nearest one above the working directory (unless run with sudo), else /etc/nixos
          
          [env: LNIX_DIR=]

      --system
          The NixOS configuration in /etc/nixos, even inside a project

      --user
          Your home-manager configuration (~/.config/home-manager)

      --nixpkgs <NIXPKGS>
          Evaluate with this nixpkgs instead of the one pinned in lnix.lock or flake.lock

      --message-format <MESSAGE_FORMAT>
          How to print errors and warnings: for people, or as JSON lines on stdout (other output then goes to stderr)
          
          [default: human]
          [possible values: human, json]

  -h, --help
          Print help
```

## `lnix enable`

```text
Enable services and modules and rebuild, e.g. `lnix enable openssh` (services.openssh), `lnix enable ly` (services.displayManager.ly)

Usage: lnix enable [OPTIONS] <NAMES>...

Arguments:
  <NAMES>...
          Module paths, the last name of one, or packages whose service to enable

Options:
      --dir <DIR>
          The directory of lightnix.toml: a NixOS configuration or a project. Default: the nearest one above the working directory (unless run with sudo), else /etc/nixos
          
          [env: LNIX_DIR=]

      --system
          The NixOS configuration in /etc/nixos, even inside a project

      --user
          Your home-manager configuration (~/.config/home-manager)

      --nixpkgs <NIXPKGS>
          Evaluate with this nixpkgs instead of the one pinned in lnix.lock or flake.lock

      --no-rebuild
          Only edit lightnix.toml

      --action <ACTION>
          What to do with the new configuration

          Possible values:
          - switch:    Build, activate and make it the boot default (nixos-rebuild switch)
          - boot:      Build and make it the boot default
          - test:      Build and activate, but do not make it the boot default
          - build:     Only build
          - dry-build: Show what would be built
          - check:     Only evaluate; needs neither root nor NixOS
          
          [default: switch]

      --message-format <MESSAGE_FORMAT>
          How to print errors and warnings: for people, or as JSON lines on stdout (other output then goes to stderr)
          
          [default: human]
          [possible values: human, json]

  -h, --help
          Print help (see a summary with '-h')
```

## `lnix disable`

```text
Disable services and modules and rebuild

Usage: lnix disable [OPTIONS] <NAMES>...

Arguments:
  <NAMES>...
          

Options:
      --dir <DIR>
          The directory of lightnix.toml: a NixOS configuration or a project. Default: the nearest one above the working directory (unless run with sudo), else /etc/nixos
          
          [env: LNIX_DIR=]

      --system
          The NixOS configuration in /etc/nixos, even inside a project

      --user
          Your home-manager configuration (~/.config/home-manager)

      --nixpkgs <NIXPKGS>
          Evaluate with this nixpkgs instead of the one pinned in lnix.lock or flake.lock

      --no-rebuild
          Only edit lightnix.toml

      --action <ACTION>
          What to do with the new configuration

          Possible values:
          - switch:    Build, activate and make it the boot default (nixos-rebuild switch)
          - boot:      Build and make it the boot default
          - test:      Build and activate, but do not make it the boot default
          - build:     Only build
          - dry-build: Show what would be built
          - check:     Only evaluate; needs neither root nor NixOS
          
          [default: switch]

      --message-format <MESSAGE_FORMAT>
          How to print errors and warnings: for people, or as JSON lines on stdout (other output then goes to stderr)
          
          [default: human]
          [possible values: human, json]

  -h, --help
          Print help (see a summary with '-h')
```

## `lnix get`

```text
Show an option: what it does, its setting in lightnix.toml and its value in the configuration

Usage: lnix get [OPTIONS] <OPTION>

Arguments:
  <OPTION>
          Dotted option path

Options:
      --dir <DIR>
          The directory of lightnix.toml: a NixOS configuration or a project. Default: the nearest one above the working directory (unless run with sudo), else /etc/nixos
          
          [env: LNIX_DIR=]

      --system
          The NixOS configuration in /etc/nixos, even inside a project

      --user
          Your home-manager configuration (~/.config/home-manager)

      --nixpkgs <NIXPKGS>
          Evaluate with this nixpkgs instead of the one pinned in lnix.lock or flake.lock

      --message-format <MESSAGE_FORMAT>
          How to print errors and warnings: for people, or as JSON lines on stdout (other output then goes to stderr)
          
          [default: human]
          [possible values: human, json]

  -h, --help
          Print help
```

## `lnix set`

```text
Set an option in lightnix.toml and rebuild, e.g. `lnix set services.openssh.enable true`, `lnix set --add users.users.alice.extraGroups video`

Usage: lnix set [OPTIONS] <OPTION> <VALUE>

Arguments:
  <OPTION>
          Dotted option path

  <VALUE>
          The value, read as the option's type says: `true`, `22`, `["a", "b"]`, or text (quoted or not)

Options:
      --add
          Add the value to the list option instead

      --remove
          Remove the value from the list option instead

      --force
          Set the option even if the option schema does not know it, or the value is not one it takes

      --dir <DIR>
          The directory of lightnix.toml: a NixOS configuration or a project. Default: the nearest one above the working directory (unless run with sudo), else /etc/nixos
          
          [env: LNIX_DIR=]

      --system
          The NixOS configuration in /etc/nixos, even inside a project

      --user
          Your home-manager configuration (~/.config/home-manager)

      --nixpkgs <NIXPKGS>
          Evaluate with this nixpkgs instead of the one pinned in lnix.lock or flake.lock

      --no-rebuild
          Only edit lightnix.toml

      --action <ACTION>
          What to do with the new configuration

          Possible values:
          - switch:    Build, activate and make it the boot default (nixos-rebuild switch)
          - boot:      Build and make it the boot default
          - test:      Build and activate, but do not make it the boot default
          - build:     Only build
          - dry-build: Show what would be built
          - check:     Only evaluate; needs neither root nor NixOS
          
          [default: switch]

      --message-format <MESSAGE_FORMAT>
          How to print errors and warnings: for people, or as JSON lines on stdout (other output then goes to stderr)
          
          [default: human]
          [possible values: human, json]

  -h, --help
          Print help (see a summary with '-h')
```

## `lnix unset`

```text
Remove an option from lightnix.toml and rebuild

Usage: lnix unset [OPTIONS] <OPTION>

Arguments:
  <OPTION>
          

Options:
      --dir <DIR>
          The directory of lightnix.toml: a NixOS configuration or a project. Default: the nearest one above the working directory (unless run with sudo), else /etc/nixos
          
          [env: LNIX_DIR=]

      --system
          The NixOS configuration in /etc/nixos, even inside a project

      --user
          Your home-manager configuration (~/.config/home-manager)

      --nixpkgs <NIXPKGS>
          Evaluate with this nixpkgs instead of the one pinned in lnix.lock or flake.lock

      --no-rebuild
          Only edit lightnix.toml

      --action <ACTION>
          What to do with the new configuration

          Possible values:
          - switch:    Build, activate and make it the boot default (nixos-rebuild switch)
          - boot:      Build and make it the boot default
          - test:      Build and activate, but do not make it the boot default
          - build:     Only build
          - dry-build: Show what would be built
          - check:     Only evaluate; needs neither root nor NixOS
          
          [default: switch]

      --message-format <MESSAGE_FORMAT>
          How to print errors and warnings: for people, or as JSON lines on stdout (other output then goes to stderr)
          
          [default: human]
          [possible values: human, json]

  -h, --help
          Print help (see a summary with '-h')
```

## `lnix rebuild`

```text
Build the configuration with the pinned nixpkgs; `switch` activates a home-manager configuration, and for a project the packages of its shell are built

Usage: lnix rebuild [OPTIONS] [ACTION]

Arguments:
  [ACTION]
          Possible values:
          - switch:    Build, activate and make it the boot default (nixos-rebuild switch)
          - boot:      Build and make it the boot default
          - test:      Build and activate, but do not make it the boot default
          - build:     Only build
          - dry-build: Show what would be built
          - check:     Only evaluate; needs neither root nor NixOS
          
          [default: switch]

Options:
      --dir <DIR>
          The directory of lightnix.toml: a NixOS configuration or a project. Default: the nearest one above the working directory (unless run with sudo), else /etc/nixos
          
          [env: LNIX_DIR=]

      --system
          The NixOS configuration in /etc/nixos, even inside a project

      --user
          Your home-manager configuration (~/.config/home-manager)

      --nixpkgs <NIXPKGS>
          Evaluate with this nixpkgs instead of the one pinned in lnix.lock or flake.lock

      --message-format <MESSAGE_FORMAT>
          How to print errors and warnings: for people, or as JSON lines on stdout (other output then goes to stderr)
          
          [default: human]
          [possible values: human, json]

  -h, --help
          Print help (see a summary with '-h')
```

## `lnix update`

```text
Move the pinned nixpkgs to the latest revision of its channel, and the packages at a version to the newest within it (`nodejs@22`), and rebuild

Usage: lnix update [OPTIONS]

Options:
      --channel <CHANNEL>
          Follow this channel from now on

      --dir <DIR>
          The directory of lightnix.toml: a NixOS configuration or a project. Default: the nearest one above the working directory (unless run with sudo), else /etc/nixos
          
          [env: LNIX_DIR=]

      --system
          The NixOS configuration in /etc/nixos, even inside a project

      --user
          Your home-manager configuration (~/.config/home-manager)

      --nixpkgs <NIXPKGS>
          Evaluate with this nixpkgs instead of the one pinned in lnix.lock or flake.lock

      --no-rebuild
          Only edit lightnix.toml

      --action <ACTION>
          What to do with the new configuration

          Possible values:
          - switch:    Build, activate and make it the boot default (nixos-rebuild switch)
          - boot:      Build and make it the boot default
          - test:      Build and activate, but do not make it the boot default
          - build:     Only build
          - dry-build: Show what would be built
          - check:     Only evaluate; needs neither root nor NixOS
          
          [default: switch]

  -y, --yes
          

      --message-format <MESSAGE_FORMAT>
          How to print errors and warnings: for people, or as JSON lines on stdout (other output then goes to stderr)
          
          [default: human]
          [possible values: human, json]

  -h, --help
          Print help (see a summary with '-h')
```

## `lnix migrate`

```text
Move the settings of configuration.nix (with --user home.nix) that are written out literally to lightnix.toml, checking that the configuration stays the same. Of a flake, also the modules of its inputs that flake.nix imports (`shojiwm.nixosModules.default`), which become lightnix.inputs pinned where flake.lock has them, and the settings written out in flake.nix

Usage: lnix migrate [OPTIONS]

Options:
      --dry-run
          Only show what would move

      --dir <DIR>
          The directory of lightnix.toml: a NixOS configuration or a project. Default: the nearest one above the working directory (unless run with sudo), else /etc/nixos
          
          [env: LNIX_DIR=]

      --system
          The NixOS configuration in /etc/nixos, even inside a project

      --user
          Your home-manager configuration (~/.config/home-manager)

      --nixpkgs <NIXPKGS>
          Evaluate with this nixpkgs instead of the one pinned in lnix.lock or flake.lock

      --no-rebuild
          Only edit lightnix.toml

      --action <ACTION>
          What to do with the new configuration

          Possible values:
          - switch:    Build, activate and make it the boot default (nixos-rebuild switch)
          - boot:      Build and make it the boot default
          - test:      Build and activate, but do not make it the boot default
          - build:     Only build
          - dry-build: Show what would be built
          - check:     Only evaluate; needs neither root nor NixOS
          
          [default: switch]

  -y, --yes
          

      --message-format <MESSAGE_FORMAT>
          How to print errors and warnings: for people, or as JSON lines on stdout (other output then goes to stderr)
          
          [default: human]
          [possible values: human, json]

  -h, --help
          Print help (see a summary with '-h')
```

## `lnix history`

```text
Show the changes lnix made to the configuration, newest first

Usage: lnix history [OPTIONS]

Options:
  -n, --limit <LIMIT>
          Show at most this many changes (0: all)
          
          [default: 10]

      --dir <DIR>
          The directory of lightnix.toml: a NixOS configuration or a project. Default: the nearest one above the working directory (unless run with sudo), else /etc/nixos
          
          [env: LNIX_DIR=]

      --system
          The NixOS configuration in /etc/nixos, even inside a project

      --user
          Your home-manager configuration (~/.config/home-manager)

      --nixpkgs <NIXPKGS>
          Evaluate with this nixpkgs instead of the one pinned in lnix.lock or flake.lock

      --message-format <MESSAGE_FORMAT>
          How to print errors and warnings: for people, or as JSON lines on stdout (other output then goes to stderr)
          
          [default: human]
          [possible values: human, json]

  -h, --help
          Print help
```

## `lnix gc`

```text
Free disk space: delete old generations of the system (with --user, of home-manager), all but the newest 3 by default, then the store paths nothing uses any more. The current and the booted generation always stay, and `lnix rollback` still goes back: it builds again

Usage: lnix gc [OPTIONS]

Options:
      --keep <KEEP>
          How many of the newest generations to keep, besides the current one
          
          [default: 3]

      --older-than <DAYS>
          Keep the generations of the last DAYS days too

      --all
          Delete all generations but the current (and the booted) one

      --optimise
          Also hard-link identical files in the store (nix-store --optimise)

      --dry-run
          Only show what would be deleted

      --user
          Your home-manager generations instead of the system's

  -y, --yes
          

      --message-format <MESSAGE_FORMAT>
          How to print errors and warnings: for people, or as JSON lines on stdout (other output then goes to stderr)
          
          [default: human]
          [possible values: human, json]

  -h, --help
          Print help
```

## `lnix rollback`

```text
Go back to the configuration before the last change (or as entry ID of `lnix history` has it) and rebuild; repeat to go further back

Usage: lnix rollback [OPTIONS] [ID]

Arguments:
  [ID]
          The entry of `lnix history` to go back to

Options:
      --dir <DIR>
          The directory of lightnix.toml: a NixOS configuration or a project. Default: the nearest one above the working directory (unless run with sudo), else /etc/nixos
          
          [env: LNIX_DIR=]

      --system
          The NixOS configuration in /etc/nixos, even inside a project

      --user
          Your home-manager configuration (~/.config/home-manager)

      --nixpkgs <NIXPKGS>
          Evaluate with this nixpkgs instead of the one pinned in lnix.lock or flake.lock

      --no-rebuild
          Only edit lightnix.toml

      --action <ACTION>
          What to do with the new configuration

          Possible values:
          - switch:    Build, activate and make it the boot default (nixos-rebuild switch)
          - boot:      Build and make it the boot default
          - test:      Build and activate, but do not make it the boot default
          - build:     Only build
          - dry-build: Show what would be built
          - check:     Only evaluate; needs neither root nor NixOS
          
          [default: switch]

  -y, --yes
          

      --message-format <MESSAGE_FORMAT>
          How to print errors and warnings: for people, or as JSON lines on stdout (other output then goes to stderr)
          
          [default: human]
          [possible values: human, json]

  -h, --help
          Print help (see a summary with '-h')
```

## `lnix develop`

```text
Enter the development shell of the project, as `nix develop` does (it is `nix develop` when the project's flake has the shell), after checking lightnix.toml and pinning its packages: `lnix develop -c cargo build`

Usage: lnix develop [OPTIONS]

Options:
  -i, --ignore-environment
          Clear the environment, as `nix develop -i` and `nix-shell --pure` do
          
          [alias: --pure]

  -c, --command <COMMAND>...
          Run this command with its arguments in the shell instead of an interactive one: everything after it belongs to it

      --dir <DIR>
          The directory of lightnix.toml: a NixOS configuration or a project. Default: the nearest one above the working directory (unless run with sudo), else /etc/nixos
          
          [env: LNIX_DIR=]

      --system
          The NixOS configuration in /etc/nixos, even inside a project

      --user
          Your home-manager configuration (~/.config/home-manager)

      --nixpkgs <NIXPKGS>
          Evaluate with this nixpkgs instead of the one pinned in lnix.lock or flake.lock

      --message-format <MESSAGE_FORMAT>
          How to print errors and warnings: for people, or as JSON lines on stdout (other output then goes to stderr)
          
          [default: human]
          [possible values: human, json]

  -h, --help
          Print help
```

## `lnix search`

```text
Search the packages of the nixpkgs the configuration is built with, e.g. `lnix search image editor`

Usage: lnix search [OPTIONS] <TERMS>...

Arguments:
  <TERMS>...
          Words that must all appear in a package's name or description

Options:
  -n, --limit <LIMIT>
          Show at most this many packages (0: all)
          
          [default: 20]

      --json
          Print the packages as a JSON array

      --dir <DIR>
          The directory of lightnix.toml: a NixOS configuration or a project. Default: the nearest one above the working directory (unless run with sudo), else /etc/nixos
          
          [env: LNIX_DIR=]

      --system
          The NixOS configuration in /etc/nixos, even inside a project

      --user
          Your home-manager configuration (~/.config/home-manager)

      --nixpkgs <NIXPKGS>
          Evaluate with this nixpkgs instead of the one pinned in lnix.lock or flake.lock

      --message-format <MESSAGE_FORMAT>
          How to print errors and warnings: for people, or as JSON lines on stdout (other output then goes to stderr)
          
          [default: human]
          [possible values: human, json]

  -h, --help
          Print help
```

## `lnix option`

```text
Find options

Usage: lnix option [OPTIONS] <COMMAND>

Commands:
  search  Search the options of the configuration, e.g. `lnix option search ssh`
  help    Print this message or the help of the given subcommand(s)

Options:
      --message-format <MESSAGE_FORMAT>
          How to print errors and warnings: for people, or as JSON lines on stdout (other output then goes to stderr)
          
          [default: human]
          [possible values: human, json]

  -h, --help
          Print help
```

## `lnix option search`

```text
Search the options of the configuration, e.g. `lnix option search ssh`

Usage: lnix option search [OPTIONS] <TERMS>...

Arguments:
  <TERMS>...
          Words that must all appear in an option's path or description

Options:
  -n, --limit <LIMIT>
          Show at most this many options (0: all)
          
          [default: 20]

      --json
          Print the options as a JSON array

      --dir <DIR>
          The directory of lightnix.toml: a NixOS configuration or a project. Default: the nearest one above the working directory (unless run with sudo), else /etc/nixos
          
          [env: LNIX_DIR=]

      --system
          The NixOS configuration in /etc/nixos, even inside a project

      --user
          Your home-manager configuration (~/.config/home-manager)

      --nixpkgs <NIXPKGS>
          Evaluate with this nixpkgs instead of the one pinned in lnix.lock or flake.lock

      --message-format <MESSAGE_FORMAT>
          How to print errors and warnings: for people, or as JSON lines on stdout (other output then goes to stderr)
          
          [default: human]
          [possible values: human, json]

  -h, --help
          Print help
```

## `lnix input`

```text
Flakes to take packages and modules from, without editing flake.nix: `lnix input add ags github:aylur/ags`, then `lnix install ags#agsFull`

Usage: lnix input [OPTIONS] <COMMAND>

Commands:
  add     Add a flake (or change its URL), locked in lnix.lock
  remove  Remove flakes
  list    List the flakes and the revisions they are locked at
  update  Lock flakes (all by default) at their latest revisions, and rebuild
  help    Print this message or the help of the given subcommand(s)

Options:
      --message-format <MESSAGE_FORMAT>
          How to print errors and warnings: for people, or as JSON lines on stdout (other output then goes to stderr)
          
          [default: human]
          [possible values: human, json]

  -h, --help
          Print help
```

## `lnix input add`

```text
Add a flake (or change its URL), locked in lnix.lock

Usage: lnix input add [OPTIONS] <NAME> <URL>

Arguments:
  <NAME>
          The name its packages are installed with: `<name>#<package>`

  <URL>
          Flake reference, e.g. `github:aylur/ags`

Options:
      --module <NAME>
          Import this module of the flake (`nixosModules.<name>`, for --user `homeManagerModules.<name>`); repeatable

      --dir <DIR>
          The directory of lightnix.toml: a NixOS configuration or a project. Default: the nearest one above the working directory (unless run with sudo), else /etc/nixos
          
          [env: LNIX_DIR=]

      --system
          The NixOS configuration in /etc/nixos, even inside a project

      --user
          Your home-manager configuration (~/.config/home-manager)

      --nixpkgs <NIXPKGS>
          Evaluate with this nixpkgs instead of the one pinned in lnix.lock or flake.lock

      --no-rebuild
          Only edit lightnix.toml

      --action <ACTION>
          What to do with the new configuration

          Possible values:
          - switch:    Build, activate and make it the boot default (nixos-rebuild switch)
          - boot:      Build and make it the boot default
          - test:      Build and activate, but do not make it the boot default
          - build:     Only build
          - dry-build: Show what would be built
          - check:     Only evaluate; needs neither root nor NixOS
          
          [default: switch]

  -y, --yes
          

      --message-format <MESSAGE_FORMAT>
          How to print errors and warnings: for people, or as JSON lines on stdout (other output then goes to stderr)
          
          [default: human]
          [possible values: human, json]

  -h, --help
          Print help (see a summary with '-h')
```

## `lnix input remove`

```text
Remove flakes

Usage: lnix input remove [OPTIONS] <NAMES>...

Arguments:
  <NAMES>...
          

Options:
      --dir <DIR>
          The directory of lightnix.toml: a NixOS configuration or a project. Default: the nearest one above the working directory (unless run with sudo), else /etc/nixos
          
          [env: LNIX_DIR=]

      --system
          The NixOS configuration in /etc/nixos, even inside a project

      --user
          Your home-manager configuration (~/.config/home-manager)

      --nixpkgs <NIXPKGS>
          Evaluate with this nixpkgs instead of the one pinned in lnix.lock or flake.lock

      --no-rebuild
          Only edit lightnix.toml

      --action <ACTION>
          What to do with the new configuration

          Possible values:
          - switch:    Build, activate and make it the boot default (nixos-rebuild switch)
          - boot:      Build and make it the boot default
          - test:      Build and activate, but do not make it the boot default
          - build:     Only build
          - dry-build: Show what would be built
          - check:     Only evaluate; needs neither root nor NixOS
          
          [default: switch]

  -y, --yes
          

      --message-format <MESSAGE_FORMAT>
          How to print errors and warnings: for people, or as JSON lines on stdout (other output then goes to stderr)
          
          [default: human]
          [possible values: human, json]

  -h, --help
          Print help (see a summary with '-h')
```

## `lnix input list`

```text
List the flakes and the revisions they are locked at

Usage: lnix input list [OPTIONS]

Options:
      --dir <DIR>
          The directory of lightnix.toml: a NixOS configuration or a project. Default: the nearest one above the working directory (unless run with sudo), else /etc/nixos
          
          [env: LNIX_DIR=]

      --system
          The NixOS configuration in /etc/nixos, even inside a project

      --user
          Your home-manager configuration (~/.config/home-manager)

      --nixpkgs <NIXPKGS>
          Evaluate with this nixpkgs instead of the one pinned in lnix.lock or flake.lock

      --message-format <MESSAGE_FORMAT>
          How to print errors and warnings: for people, or as JSON lines on stdout (other output then goes to stderr)
          
          [default: human]
          [possible values: human, json]

  -h, --help
          Print help
```

## `lnix input update`

```text
Lock flakes (all by default) at their latest revisions, and rebuild

Usage: lnix input update [OPTIONS] [NAMES]...

Arguments:
  [NAMES]...
          

Options:
      --dir <DIR>
          The directory of lightnix.toml: a NixOS configuration or a project. Default: the nearest one above the working directory (unless run with sudo), else /etc/nixos
          
          [env: LNIX_DIR=]

      --system
          The NixOS configuration in /etc/nixos, even inside a project

      --user
          Your home-manager configuration (~/.config/home-manager)

      --nixpkgs <NIXPKGS>
          Evaluate with this nixpkgs instead of the one pinned in lnix.lock or flake.lock

      --no-rebuild
          Only edit lightnix.toml

      --action <ACTION>
          What to do with the new configuration

          Possible values:
          - switch:    Build, activate and make it the boot default (nixos-rebuild switch)
          - boot:      Build and make it the boot default
          - test:      Build and activate, but do not make it the boot default
          - build:     Only build
          - dry-build: Show what would be built
          - check:     Only evaluate; needs neither root nor NixOS
          
          [default: switch]

  -y, --yes
          

      --message-format <MESSAGE_FORMAT>
          How to print errors and warnings: for people, or as JSON lines on stdout (other output then goes to stderr)
          
          [default: human]
          [possible values: human, json]

  -h, --help
          Print help (see a summary with '-h')
```

## `lnix schema`

```text
The option schema of lightnix.toml for editors, and schema tooling

Usage: lnix schema [OPTIONS] <COMMAND>

Commands:
  write        Write lightnix/schema.json, the JSON Schema editors (taplo, tombi) use to complete and check lightnix.toml; `init` and `update` write it too, run this after adding modules to configuration.nix
  extract      Extract the option schema IR of NixOS (or home-manager) from nixpkgs
  stats        Show how much of a schema IR is representable in TOML
  json-schema  Convert a schema IR into JSON Schema for taplo / tombi
  help         Print this message or the help of the given subcommand(s)

Options:
      --message-format <MESSAGE_FORMAT>
          How to print errors and warnings: for people, or as JSON lines on stdout (other output then goes to stderr)
          
          [default: human]
          [possible values: human, json]

  -h, --help
          Print help
```

## `lnix schema write`

```text
Write lightnix/schema.json, the JSON Schema editors (taplo, tombi) use to complete and check lightnix.toml; `init` and `update` write it too, run this after adding modules to configuration.nix

Usage: lnix schema write [OPTIONS]

Options:
      --dir <DIR>
          The directory of lightnix.toml: a NixOS configuration or a project. Default: the nearest one above the working directory (unless run with sudo), else /etc/nixos
          
          [env: LNIX_DIR=]

      --system
          The NixOS configuration in /etc/nixos, even inside a project

      --user
          Your home-manager configuration (~/.config/home-manager)

      --nixpkgs <NIXPKGS>
          Evaluate with this nixpkgs instead of the one pinned in lnix.lock or flake.lock

      --message-format <MESSAGE_FORMAT>
          How to print errors and warnings: for people, or as JSON lines on stdout (other output then goes to stderr)
          
          [default: human]
          [possible values: human, json]

  -h, --help
          Print help
```

## `lnix schema extract`

```text
Extract the option schema IR of NixOS (or home-manager) from nixpkgs

Usage: lnix schema extract [OPTIONS] --output <OUTPUT>

Options:
      --scope <SCOPE>
          [default: nixos]
          [possible values: nixos, home]

      --nixpkgs <NIXPKGS>
          nixpkgs source tree (defaults to <nixpkgs>)

      --home-manager <HOME_MANAGER>
          home-manager source tree (defaults to <home-manager>)

      --system <SYSTEM>
          

      --configuration <CONFIGURATION>
          Include the options declared by this configuration.nix's (or home.nix's) imports (it must import the LightNix library)

  -j, --jobs <JOBS>
          Parallel evaluations (each uses ~0.7 GB of memory)

  -o, --output <OUTPUT>
          

      --message-format <MESSAGE_FORMAT>
          How to print errors and warnings: for people, or as JSON lines on stdout (other output then goes to stderr)
          
          [default: human]
          [possible values: human, json]

  -h, --help
          Print help
```

## `lnix schema stats`

```text
Show how much of a schema IR is representable in TOML

Usage: lnix schema stats [OPTIONS] <IR>

Arguments:
  <IR>
          

Options:
      --message-format <MESSAGE_FORMAT>
          How to print errors and warnings: for people, or as JSON lines on stdout (other output then goes to stderr)
          
          [default: human]
          [possible values: human, json]

  -h, --help
          Print help
```

## `lnix schema json-schema`

```text
Convert a schema IR into JSON Schema for taplo / tombi

Usage: lnix schema json-schema [OPTIONS] --output <OUTPUT> <IR>

Arguments:
  <IR>
          

Options:
  -o, --output <OUTPUT>
          

      --loose
          Allow keys that are not declared options

      --include-internal
          

      --message-format <MESSAGE_FORMAT>
          How to print errors and warnings: for people, or as JSON lines on stdout (other output then goes to stderr)
          
          [default: human]
          [possible values: human, json]

  -h, --help
          Print help
```

## `lnix recipe`

```text
Recipe tooling

Usage: lnix recipe [OPTIONS] <COMMAND>

Commands:
  generate  Generate recipes from a schema IR (nix/recipes/<scope>/generated.toml); those of home-manager only suggest modules
  help      Print this message or the help of the given subcommand(s)

Options:
      --message-format <MESSAGE_FORMAT>
          How to print errors and warnings: for people, or as JSON lines on stdout (other output then goes to stderr)
          
          [default: human]
          [possible values: human, json]

  -h, --help
          Print help
```

## `lnix recipe generate`

```text
Generate recipes from a schema IR (nix/recipes/<scope>/generated.toml); those of home-manager only suggest modules

Usage: lnix recipe generate [OPTIONS] --output <OUTPUT> <IR>

Arguments:
  <IR>
          

Options:
  -o, --output <OUTPUT>
          

      --nixpkgs <NIXPKGS>
          nixpkgs the IR was extracted from (defaults to <nixpkgs>)

      --system <SYSTEM>
          

  -j, --jobs <JOBS>
          Parallel evaluations (each uses ~0.7 GB of memory)

      --no-verify
          Skip evaluating each recipe; applied recipes then keep installing the package explicitly

      --message-format <MESSAGE_FORMAT>
          How to print errors and warnings: for people, or as JSON lines on stdout (other output then goes to stderr)
          
          [default: human]
          [possible values: human, json]

  -h, --help
          Print help
```
