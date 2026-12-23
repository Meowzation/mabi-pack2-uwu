# Mabinogi Pack Utilities 2

This repository is based on the original [`regomne/mabi-pack2`](https://github.com/regomne/mabi-pack2) project. This version is a maintained derivative/fork with additional changes, while keeping credit to the original work.

New pack utilities for Mabinogi.

Works on *.it* packages.

Can run both in Windows and \*nix/MacOS. Includes a Command-Line Interface (CLI) and a Graphical User Interface (GUI).

## Build

Use Rust 1.70 or above.

Build both the CLI and GUI executables:
```bash
cargo build --release
```

## Setup & Encryption Salts

Both the CLI and GUI require a `salt_keys.json` file in the same directory as the executable to decrypt or encrypt `.it` packages.
If you do not have one, create it based on `salt_keys.example.json` containing the specific salt keys for your region's client.
The tools find the right salt for each pack automatically and never print salts; they show a label such as `salt #9 (fp 91d5add0)` instead (its position in the file and a short fingerprint for comparing packs). Keep `salt_keys.json` out of git.

```json
{
  "salt_keys": [
    "YourSaltHere"
  ]
}
```

## Usage (GUI)

A graphical interface is included for easier interaction. You can build and run it directly using Cargo:
```bash
cargo run --release --bin mabi-pack2-gui
```
Or, if you have already built it using the command above, you can launch the executable directly:
```bash
./target/release/mabi-pack2-gui
```

## Usage (CLI)

```
USAGE:
    mabi-pack2 [SUBCOMMAND]

OPTIONS:
    -h, --help       Print help information
    -V, --version    Print version information

SUBCOMMANDS:
    extract      Extract a .it pack (or all .it packs in a folder, in load order)
    help         Print this message or the help of the given subcommand(s)
    list         Output the file list of a .it pack (or all .it packs in a folder)
    overrides    Show which official files each custom pack replaces, salt or separator
                 mismatches, and custom packs that collide
    pack         Create a .it pack
    verify       Check a finished pack: paths, readability, build-folder match and
                 official salt/separators
```

Folders are processed in file-name order (case-insensitive). The game appears to load packs in that order, with later packs overriding earlier ones; that is why custom pack names must start after `d`. This order is inferred, not confirmed, and `overrides` and `--match-official` rely on it.

### Examples

**Extract all `.xml` and `.txt` files from a pack:**
```bash
mabi-pack2 extract -i D:\Mabinogi\package\data_00788.it -o D:\data --filter "\.xml" --filter "\.txt"
```

**Batch extract from ALL packages in a folder:**
```bash
mabi-pack2 extract -i D:\Mabinogi\package -o D:\Mabi_Extracted -f "(?i)chick.*wav"
```

**Extract from the official `data_*.it` packs only, ignoring installed mods:**
```bash
mabi-pack2 extract -i D:\Mabinogi\package -o D:\Mabi_Extracted -f "MRD3_LM" --official-only
```

Extraction refuses a pack whose file paths would land outside the output folder (`..`, absolute paths or drive letters) and writes nothing from it.

**List all files of a pack or folder:**
```bash
mabi-pack2 list -i D:\Mabinogi\package\data_00000.it
mabi-pack2 list -i D:\Mabinogi\package
```

**Pack a mod that replaces official files:**
```bash
mabi-pack2 pack -i D:\mods\zoom -o zoom_69.it --match-official D:\Mabinogi\package --backslash-paths
```
This finds the official `data_*.it` packs holding each file and copies their salt and exact letter case. If the files come from packs with different salts, it uses the most common salt and lists the others. Path separators follow `--backslash-paths` (packs made on Windows use `\`); official packs store `/`.

Whether the game requires a replacement to use the same salt as the pack it replaces is unclear. In one in-game test a mod was ignored until it was repacked with the replaced pack's salt, but popular mod sets use a single salt for every pack. Matching the salt is the safer choice; official salts can change with game updates, so re-run it after an update.

**Pack with the salt (and separators) of an existing pack:**
```bash
mabi-pack2 pack -i D:\mods\zoom -o zoom_69.it --salt-from D:\Mabinogi\package\data_01531.it
```

**Check a finished pack:**
```bash
mabi-pack2 verify -i zoom_69.it --build D:\mods\zoom --official D:\Mabinogi\package
```
Checks the file name, that every path is safe and under `data/`, that every file decrypts and decompresses, and that the contents match the build folder byte for byte; any of these failing exits with code 1. With `--official` it also warns when the salt differs from the official packs being replaced and notes separator differences. It can't prove the game will use the pack; that still needs an in-game test.

**See what installed mods replace and where they collide:**
```bash
mabi-pack2 overrides -i D:\Mabinogi\package
mabi-pack2 overrides -i D:\Mabinogi\package --details
```

**Pack files to a .it file (Requires `-s` parameter or first key in JSON):**
```bash
mabi-pack2 pack -i D:\Mabinogi\pkg -o custom_01.it
mabi-pack2 pack -i D:\Mabinogi\pkg -o custom_01.it -s "YourSaltHere"
```

### Important packing rules

When creating a new `.it` file, keep these requirements in mind:

- **The output filename should follow this exact format:**
  - `<name>_<number>.it`
  - `<name>` must be a **single name part** (no extra underscores)
  - `<name>` must start with a letter after `d` — for example `e`, `f`, `g`, etc.
  - where `<number>` is **1 to 5 digits** (`0` to `99999`)
- Examples:
  - Valid: `eapple_01.it`, `zoom_711.it`, `uppercut_0.it`
  - Invalid: `apple_01.it`, `dapple_01.it`, `e_chick_01.it`
- **The input folder must contain `data/` directly, or exactly one folder that contains `data/`.**
  - Both work: `data/sound/chick.wav` or `test/data/sound/chick.wav`
  - With the wrapper form, the wrapper is not stored: archive paths still begin with `data/`.
- Archive paths use the host's separator by default (`/` on macOS and Linux, `\` on Windows). Use `--backslash-paths` to store `\`, or `--salt-from` to copy another pack's style. Packs made on Windows, including most working mods, use `\`; official packs use `/`.
- `.DS_Store`, `._*`, `Thumbs.db` and `desktop.ini` are skipped.
- The pack is written to `<name>.it.partial` and renamed when finished, so a failed pack never leaves a broken file behind.

Example:

```text
test/
└── data/
    └── sound/
        └── chick.wav
```

*Note:* Renaming of \*.it files is not allowed, or extracting and listing will fail.

## License

This program is distributed under the MIT License.
