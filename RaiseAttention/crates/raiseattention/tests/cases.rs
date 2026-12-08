//! every directory in tests/cases is a small project, and expected.txt beside it is what
//! `raiseattention check` should say of it. expected-by-root.txt, where there is one, is
//! what `check --by-root` should
//!
//! to write the expected.txt files anew, run the tests with RAISEATTENTION_BLESS=1,
//! and read the diff before believing it

use std::collections::HashMap;
use std::path::Path;

use raiseattention::flow::analyse;
use raiseattention::report;
use raiseattention::world::{Cache, Config, World};

#[test]
fn cases() {
    let cases = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cases");
    let bless = std::env::var_os("RAISEATTENTION_BLESS").is_some();

    let mut directories: Vec<_> = std::fs::read_dir(&cases)
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .collect();
    directories.retain(|directory| directory.is_dir());
    directories.sort();
    assert!(!directories.is_empty());

    let mut failed = Vec::new();
    for directory in directories {
        // nothing installed is read but what a case brings, so a case says the same on
        // every machine
        let mut config = Config::load(&directory).unwrap();
        config.external &= config.venv.is_some();

        let mut world = World::open(&directory, config, &HashMap::new(), Cache::new()).unwrap();
        let analysis = analyse(&mut world);
        // with the calls it couldn't place, so a case shows what it isn't looking at too
        let said = report::text(&world, &analysis, false, true);

        let expected = directory.join("expected.txt");
        if bless {
            std::fs::write(&expected, &said).unwrap();
        } else if std::fs::read_to_string(&expected).unwrap_or_default() != said {
            let name = directory
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned();
            eprintln!("--- {name} said:\n{said}");
            failed.push(name);
        }

        // and grouped by root, where a case asks for it
        let expected = directory.join("expected-by-root.txt");
        if expected.is_file() {
            let said = report::by_root(&world, &analysis, false, true);
            if bless {
                std::fs::write(&expected, &said).unwrap();
            } else if std::fs::read_to_string(&expected).unwrap() != said {
                let name = directory.file_name().unwrap().to_string_lossy();
                eprintln!("--- {name}, by root, said:\n{said}");
                failed.push(format!("{name}, by root"));
            }
        }
    }

    assert!(
        failed.is_empty(),
        "cases that didn't say what was expected: {failed:?}"
    );
}

/// every hash map is seeded anew, so a run that leans on one's order differs within
/// a few tries. the case has to have something whose order can differ: one origin
/// with many ways out
#[test]
fn says_the_same_every_time() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cases/routes");

    let said: Vec<String> = (0..20)
        .map(|_| {
            let mut world =
                World::open(&directory, Config::default(), &HashMap::new(), Cache::new()).unwrap();
            let analysis = analyse(&mut world);
            report::json(&world, &analysis, true) + &report::text(&world, &analysis, true, true)
        })
        .collect();

    assert!(said.windows(2).all(|pair| pair[0] == pair[1]));
}
