# Mabinogi Pack Utilities 2

Lists, extracts and creates `.it` packs. Based on
[regomne/mabi-pack2](https://github.com/regomne/mabi-pack2).

## Setup

1. Install [Rust](https://rustup.rs) and run `cargo build --release` in this folder.
2. Copy `salt_keys.example.json` to `salt_keys.json` and add your client's salts.

The programs are in `target/release`. If you move them, keep `salt_keys.json`
next to them.

## Use

Open `mabi-pack2-gui`, or use the command line:

```powershell
# List files
mabi-pack2 list -i D:\Mabinogi\package

# Extract files (-f is a regex, --official-only skips mods)
mabi-pack2 extract -i D:\Mabinogi\package -o D:\extracted -f "chick.*wav" --official-only

# Pack a mod that replaces game files
mabi-pack2 pack -i D:\mods\zoom -o zoom_69.it --match-official D:\Mabinogi\package

# Check a pack
mabi-pack2 verify -i zoom_69.it --build D:\mods\zoom --official D:\Mabinogi\package

# See what your mods replace and which ones collide
mabi-pack2 overrides -i D:\Mabinogi\package
```

`mabi-pack2 <command> --help` shows every option.

## Packing

- Pack names look like `zoom_69.it`: starting with e–z, one underscore, then up
  to 5 digits.
- The mod folder must contain `data/`.
- Don't rename `.it` files, or they won't open.
- On macOS and Linux, `--backslash-paths` stores paths the way Windows-made
  packs do.

## License

[MIT](LICENSE-MIT)
