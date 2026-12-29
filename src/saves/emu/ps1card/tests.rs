use super::*;

/// A formatted card with these saves, a block each, and one that was deleted.
pub(crate) fn card(saves: &[&str]) -> Vec<u8> {
    let mut out = vec![0xff; SIZE as usize];
    let mut frame = |i: usize, state: u8, name: &str| {
        let f = &mut out[i * FRAME..(i + 1) * FRAME];
        f.fill(0);
        f[0] = state;
        f[8..10].fill(0xff);
        f[10..10 + name.len()].copy_from_slice(name.as_bytes());
        f[127] = f[..127].iter().fold(0, |a, b| a ^ b);
    };
    for i in 1..=BLOCKS {
        match saves.get(i - 1) {
            Some(name) => frame(i, FIRST, name),
            None if i == saves.len() + 1 => frame(i, 0xa1, "BASLUS-99999GONE"),
            None => frame(i, 0xa0, ""),
        }
    }
    out[..2].copy_from_slice(b"MC");
    out
}

#[test]
fn the_saves_on_a_card_are_told() {
    let t = tempfile::tempdir().unwrap();
    let p = t.path().join("a.mcd");
    let of = |bytes: &[u8]| {
        std::fs::write(&p, bytes).unwrap();
        saves(&p)
    };
    assert_eq!(of(&card(&[])), Some(vec![]));
    // (A name may fill its place.)
    let two = ["BASLUS-12345QUEST", "BESLES-54321RACER-01"];
    assert_eq!(of(&card(&two)), Some(two.map(String::from).to_vec()));
    // Not formatted yet; no card: another size, or something else.
    assert_eq!(of(&vec![0xff; SIZE as usize]), Some(vec![]));
    assert_eq!((read(&vec![0xff; SIZE as usize]), read(&vec![0; SIZE as usize])), (Card::Blank, Card::Not));
    assert_eq!((of(&card(&two)[1..]), of(&vec![0; SIZE as usize])), (None, None));
    assert_eq!(saves(&t.path().join("gone.mcd")), None);
}

#[test]
fn a_save_that_was_written_again_is_another_version() {
    let mut b = card(&["BASLUS-12345QUEST", "BESLES-54321RACER"]);
    // The first goes on in block 5, and from there to nowhere.
    b[FRAME + 8..FRAME + 10].copy_from_slice(&4u16.to_le_bytes());
    let of = |b: &[u8]| {
        let Card::Saves(Some(v)) = read(b) else { panic!() };
        v
    };
    let then = of(&b);
    assert_eq!(then[0].files[0].1, 2 * BLOCK as u32);
    b[5 * BLOCK] ^= 1;
    let now = ps2card::compare(&then, &of(&b));
    assert_eq!((now.changed.len(), now.changed[0].folder.as_str(), now.new.len()), (1, "BASLUS-12345QUEST", 0));
    // Around in a ring: it ends.
    b[5 * FRAME + 8..5 * FRAME + 10].copy_from_slice(&0u16.to_le_bytes());
    assert_eq!(of(&b)[0].files[0].1, (BLOCKS * BLOCK) as u32);
}
