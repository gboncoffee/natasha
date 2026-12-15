//! Rhymes: those of the word at the cursor, found in the dictionary of
//! `~/nat` (a small one here) and shown in a new window. `$NATASHA_HOME`
//! stands for the home directory, a fresh one for this test binary.

use std::time::{Duration, Instant};

use natasha_editor::{Action, Editor, Motion, NoLayout};

const AFF: &str = "SET UTF-8
FLAG UTF-8

SFX S Y 1
SFX S   0     es     r

SFX D Y 1
SFX D   ar    ador   ar
";

const DIC: &str = "5
amor/S
flor/S
cantar/D
dor
mar
";

fn keys(e: &mut Editor, names: &[&str]) {
    for k in names {
        assert!(e.key(k, &NoLayout), "no binding for {k}");
    }
}

/// Polls until nothing runs (at most ten seconds).
fn wait(e: &mut Editor) {
    let start = Instant::now();
    while e.running() {
        assert!(start.elapsed() < Duration::from_secs(10), "it never came: {}", e.status);
        e.poll();
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn the_rhymes_of_a_word_show_in_a_new_window() {
    let home = std::env::temp_dir().join(format!("natasha-rhymes-ed-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(home.join("nat")).unwrap();
    // SAFETY: the only test of this binary.
    unsafe { std::env::set_var("NATASHA_HOME", &home) };
    let mut e = Editor::from_source("<verse>\nA‧ˈ dor‧ de um‧ a‧ˈmor\n</verse>\n").unwrap();
    e.run(&Action::Move(Motion::DocEnd), &NoLayout);
    // Without a dictionary, where it goes.
    keys(&mut e, &["F7"]);
    wait(&mut e);
    assert!(e.windows.is_empty());
    assert!(e.status.contains("pt_BR.dic") && e.status.contains("README"), "{}", e.status);
    // With one: the rhymes of the word before the cursor, its scansion
    // aside, in a document without a name.
    std::fs::write(home.join("nat/pt_BR.dic"), DIC).unwrap();
    std::fs::write(home.join("nat/pt_BR.aff"), AFF).unwrap();
    keys(&mut e, &["F7"]);
    assert!(e.status.starts_with("finding the rhymes of “amor”"), "{}", e.status);
    wait(&mut e);
    assert_eq!(e.status, "the rhymes of “amor” are in a new window");
    let w = e.windows.pop().expect("a window of rhymes");
    assert_eq!(w.name, None);
    assert!(!w.modified());
    assert_eq!(
        w.doc.body(),
        "<h1>Rhymes of “amor”</h1>\n-or: 2 words of the dictionary, 1 form of others\n<h2>Words</h2>\n<h3>1 syllable</h3>\ndor\nflor\n\
         <h2>Forms of other words</h2>\n<h3>3 syllables</h3>\ncantador"
    );
    // The word selected.
    e.run(&Action::Move(Motion::DocStart), &NoLayout);
    keys(&mut e, &["Right", "Shift+End"]);
    e.run(&Action::Rhymes, &NoLayout);
    assert!(e.status.starts_with("finding the rhymes of “A dor de um amor”"), "{}", e.status);
    wait(&mut e);
    let _ = std::fs::remove_dir_all(&home);
}
