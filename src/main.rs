use clap::{arg, Command};
use mabi_pack2::common::normalize_name;
use mabi_pack2::official::{self, is_official_pack_name};
use mabi_pack2::{extract, list, pack, salt_discovery};
use std::collections::HashMap;
use std::path::Path;

fn file_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn run_pack_command(matches: &clap::ArgMatches) -> Result<(), anyhow::Error> {
    let input = matches.value_of("input").unwrap();
    let output = matches.value_of("output").unwrap();
    let salts = salt_discovery::get_json_salts();
    let backslash = matches.is_present("backslash-paths");
    let mut renames = HashMap::new();

    let (salt, path_style) = if let Some(dir) = matches.value_of("match-official") {
        let files = pack::collect_pack_files(input)?;
        let names: Vec<String> = files
            .files
            .iter()
            .map(|rel| normalize_name(&pack::archive_name(rel, pack::PathStyle::Slash)))
            .collect();
        println!("Scanning official packs in {} ...", dir);
        let plan = official::plan_match(&names, dir, &salts)?;
        for line in &plan.report {
            println!("  {}", line);
        }
        renames = plan.renames;
        let style = if backslash {
            pack::PathStyle::Backslash
        } else {
            pack::PathStyle::Native
        };
        (plan.salt.salt, style)
    } else if let Some(src) = matches.value_of("salt-from") {
        let (found, style) = official::salt_from(src, &salts)?;
        let path_style = if backslash {
            pack::PathStyle::Backslash
        } else {
            style.unwrap_or(pack::PathStyle::Native)
        };
        println!(
            "Using {} from {}{}",
            found.label(),
            file_name(src),
            match (backslash, style) {
                (true, _) => ", with '\\' separators from --backslash-paths".to_string(),
                (false, Some(s)) => format!(", and its {}", s.describe()),
                (false, None) => ", with native separators (its paths mix both styles)".to_string(),
            }
        );
        (found.salt, path_style)
    } else {
        let salt = match matches.value_of("salt") {
            Some(s) => s.to_string(),
            None => salts.into_iter().next().ok_or_else(|| {
                anyhow::Error::msg("No salt provided. A valid salt must be specified via -s, --salt-from, --match-official or within 'salt_keys.json'.")
            })?,
        };
        let style = if backslash {
            pack::PathStyle::Backslash
        } else {
            pack::PathStyle::Native
        };
        (salt, style)
    };

    let opts = pack::PackOptions {
        compress_ext: matches
            .values_of("compress-format")
            .map(|e| e.collect())
            .unwrap_or(vec![]),
        salt: &salt,
        path_style,
        renames,
    };
    let s = pack::run_pack_with_options(input, output, &opts)?;
    println!(
        "Packed {} files into {} ({}, {})",
        s.files,
        output,
        salt_discovery::describe_salt(&salt),
        path_style.describe()
    );
    if s.skipped_junk > 0 {
        println!("Skipped {} junk files (.DS_Store, ._*, Thumbs.db, desktop.ini)", s.skipped_junk);
    }
    Ok(())
}

fn main() {
    let args = Command::new("Mabinogi pack utilities 2")
        .version("v1.3.1")
        .author("regomne <fallingsunz@gmail.com>")
        .after_help("\
EXAMPLES:
  # Extract specific files matching a regex pattern from ALL packs in a directory:
  mabi-pack2.exe extract -i \"E:\\mabi\\package\" -o \"E:\\Extracted\" -f \"(?i)chick.*wav\"

  # Extract from the official data_*.it packs only, skipping installed mods:
  mabi-pack2.exe extract -i \"E:\\mabi\\package\" -o \"E:\\Extracted\" -f \"MRD3_LM\" --official-only

  # List files inside a single pack, or all packs in a directory:
  mabi-pack2.exe list -i \"E:\\mabi\\package\\data_00000.it\"
  mabi-pack2.exe list -i \"E:\\mabi\\package\"

  # Pack a mod with the salt and letter case of the official packs it replaces:
  mabi-pack2.exe pack -i \"E:\\Custom_Mods\" -o \"custom_01.it\" --match-official \"E:\\mabi\\package\" --backslash-paths

  # Pack with the salt (and separators) of an existing pack:
  mabi-pack2.exe pack -i \"E:\\Custom_Mods\" -o \"custom_01.it\" --salt-from \"E:\\mabi\\package\\data_01531.it\"

  # Pack a directory using a specific encryption salt:
  mabi-pack2.exe pack -i \"E:\\Custom_Mods\" -o \"custom_01.it\" -s \"YourSaltHere\"

  # Check a finished pack against its build folder and the official packs:
  mabi-pack2.exe verify -i \"custom_01.it\" --build \"E:\\Custom_Mods\" --official \"E:\\mabi\\package\"

  # Show which official files each installed mod replaces, and mods that collide:
  mabi-pack2.exe overrides -i \"E:\\mabi\\package\"
")
        .subcommand(
            Command::new("pack")
                .about("Create a .it pack")
                .arg(arg!(-i --input <FOLDER> "Set the input folder to pack"))
                .arg(arg!(-o --output <PACK_NAME> "Set the output .it file name"))
                .arg(arg!(-s --salt <SALT> "Specify custom salt for encryption (default: the first salt in salt_keys.json)").required(false))
                .arg(
                    arg!(--"salt-from" <PACK> "Use the salt of an existing .it pack, and its path separators unless --backslash-paths is given")
                        .required(false)
                        .conflicts_with("salt"),
                )
                .arg(
                    arg!(--"match-official" <PACKAGE_FOLDER> "Find the official data_*.it packs holding these files and copy their salt and letter case")
                        .required(false)
                        .conflicts_with_all(&["salt", "salt-from"]),
                )
                .arg(arg!(--"backslash-paths" "Store archive entry paths with Windows-style backslashes").required(false))
                .arg(arg!(-a --additional_data "DEPRECATED: Add original filename to package").hide(true))
                .arg(
                    arg!(-f --"compress-format" <EXTENSTION> ... "Add an extension to compress in .it (Default: txt xml dds pmg set raw)")
                        .required(false)
                        .number_of_values(1)
                )
        )
        .subcommand(
            Command::new("extract")
                .about("Extract a .it pack (or all .it packs in a folder, in load order)")
                .arg(arg!(-i --input <PACK_NAME> "Set the input pack name or folder to extract"))
                .arg(arg!(-o --output <FOLDER> "Set the output folder"))
                .arg(
                    arg!(-f --filter <FILTER> ... "Set a filter when extracting, in regexp, multiple occurrences mean OR")
                        .required(false)
                        .number_of_values(1)
                )
                .arg(arg!(--"official-only" "Only read the official data_*.it packs, skipping custom mods").required(false))
                .arg(arg!(-c --check_additional "DEPRECATED: check additional data of filename").hide(true)),
        )
        .subcommand(
            Command::new("list")
                .about("Output the file list of a .it pack (or all .it packs in a folder)")
                .arg(arg!(-i --input <PACK_NAME> "Set the input pack name or folder to list"))
                .arg(
                    arg!(-o --output <LIST_FILE_NAME> "Set the list file name, output to stdout if not set")
                        .required(false)
                )
                .arg(arg!(-c --check_additional "DEPRECATED: check additional data of filename").hide(true)),
        )
        .subcommand(
            Command::new("verify")
                .about("Check a finished pack: paths, readability, build-folder match and official salt/separators")
                .arg(arg!(-i --input <PACK_NAME> "The .it pack to check"))
                .arg(arg!(--build <FOLDER> "Compare every file with this build folder").required(false))
                .arg(arg!(--official <PACKAGE_FOLDER> "Compare salt and paths with the official data_*.it packs here").required(false)),
        )
        .subcommand(
            Command::new("overrides")
                .about("Show which official files each custom pack replaces, salt or separator mismatches, and custom packs that collide")
                .arg(arg!(-i --input <PACKAGE_FOLDER> "The package folder to inspect"))
                .arg(arg!(--details "List every replaced file").required(false)),
        )
        .get_matches();

    let ret = match if let Some(matches) = args.subcommand_matches("list") {
        let input = matches.value_of("input").unwrap();
        if matches.is_present("check_additional") {
            println!("WARNING: --check_additional has been deprecated");
        }
        let inputs = official::sorted_pack_files(input);
        let mut all_success = true;
        for file in &inputs {
            match salt_discovery::discover_salt_with_defaults(file, vec![]) {
                Ok(found) => {
                    if inputs.len() > 1 {
                        println!("-- Listing {} ({}) --", file, found.label());
                    }
                    if let Err(e) = list::run_list(file, matches.value_of("output"), Some(&found.salt)) {
                        println!("Failed to list {}: {}", file, e);
                        all_success = false;
                    }
                }
                Err(e) => {
                    println!("Salt discovery failed for {}: {}", file, e);
                    all_success = false;
                }
            }
        }
        if inputs.is_empty() {
            println!("No .it files found in the specified input.");
        }
        if all_success { Ok(()) } else { Err(anyhow::Error::msg("One or more files failed to list")) }
    } else if let Some(matches) = args.subcommand_matches("extract") {
        let input = matches.value_of("input").unwrap();
        if matches.is_present("check_additional") {
            println!("WARNING: --check_additional has been deprecated");
        }
        let mut inputs = official::sorted_pack_files(input);
        if matches.is_present("official-only") {
            let before = inputs.len();
            inputs.retain(|p| is_official_pack_name(&file_name(p)));
            println!("Official packs only: {} of {} packs", inputs.len(), before);
        }
        let mut all_success = true;
        for file in &inputs {
            match salt_discovery::discover_salt_with_defaults(file, vec![]) {
                Ok(found) => {
                    if inputs.len() > 1 {
                        println!("-- Extracting {} ({}) --", file, found.label());
                    }
                    if let Err(e) = extract::run_extract_with_salt(
                        file,
                        matches.value_of("output").unwrap(),
                        matches
                            .values_of("filter")
                            .map(|e| e.collect())
                            .unwrap_or(vec![]),
                        Some(&found.salt),
                    ) {
                        println!("Failed to extract {}: {:#}", file, e);
                        all_success = false;
                    }
                }
                Err(e) => {
                    println!("Salt discovery failed for {}: {}", file, e);
                    all_success = false;
                }
            }
        }
        if inputs.is_empty() {
            println!("No .it files found in the specified input.");
        }
        if all_success { Ok(()) } else { Err(anyhow::Error::msg("One or more files failed to extract")) }
    } else if let Some(matches) = args.subcommand_matches("pack") {
        if matches.is_present("additional_data") {
            println!("WARNING: --additional_data has been deprecated");
        }
        run_pack_command(matches)
    } else if let Some(matches) = args.subcommand_matches("verify") {
        official::run_verify(
            matches.value_of("input").unwrap(),
            matches.value_of("build"),
            matches.value_of("official"),
            &salt_discovery::get_json_salts(),
        )
        .and_then(|ok| if ok { Ok(()) } else { Err(anyhow::Error::msg("verification failed")) })
    } else if let Some(matches) = args.subcommand_matches("overrides") {
        official::run_overrides(
            matches.value_of("input").unwrap(),
            &salt_discovery::get_json_salts(),
            matches.is_present("details"),
        )
    } else {
        println!("please select a subcommand (type --help to get details)");
        Ok(())
    } {
        Err(e) => {
            println!("Err: {:?}", e);
            1
        }
        _ => 0,
    };
    std::process::exit(ret);
}
