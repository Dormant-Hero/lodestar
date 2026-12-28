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
    // Not a card: another size, or not formatted.
    assert_eq!(of(&card(&two)[1..]), None);
    assert_eq!(of(&vec![0xff; SIZE as usize]), None);
    assert_eq!(saves(&t.path().join("gone.mcd")), None);
}
