use super::*;

fn fav(on: bool, at: i64) -> Kept {
    Kept { at, ..Kept::before(Value::Favourite(on)) }
}

fn note(text: &str, at: i64) -> Kept {
    Kept { at, ..Kept::before(Value::Notes(text.into())) }
}

fn tagged(tags: &[&str], at: i64) -> Kept {
    Kept { at, ..Kept::before(Value::Tags(tags.iter().map(|t| t.to_string()).collect())) }
}

/// Whichever PC asks the other.
fn agreed(a: &Kept, b: &Kept) -> Kept {
    let c = agree(a, b);
    assert_eq!(c, agree(b, a));
    c
}

#[test]
fn nothing_from_before_is_lost() {
    let was = |v| Kept::before(v);
    assert_eq!(agreed(&fav(true, 0), &fav(false, 0)).value, Value::Favourite(true));
    let c = agreed(&tagged(&["RPG", "Sofa"], 0), &tagged(&["rpg", "Short"], 0));
    assert_eq!(c.value, tagged(&["rpg", "Short", "Sofa"], 0).value);
    let (played, none) = (Value::Completion(Some(CompletionStatus::Beaten)), Value::Completion(None));
    assert_eq!(agreed(&was(played.clone()), &was(none)).value, played);
    let gave_up = Value::Completion(Some(CompletionStatus::Abandoned));
    assert_eq!(agreed(&was(played.clone()), &was(gave_up)).value, played, "the one that is further along");
    assert_eq!(agreed(&was(Value::Score(Some(70))), &was(Value::Score(Some(85)))).value, Value::Score(Some(85)));
    let c = agreed(&note("Boss: use fire", 0), &note("Key is in the well", 0));
    assert_eq!(c.value, Value::Notes("Key is in the well\n\n* * *\n\nBoss: use fire".into()));
    // (A third PC comes later: its notes aren't lost either, and its favourite is one.)
    let c = agreed(&note("Buy potions", 0), &note("Key is in the well", 900));
    assert_eq!(c.value, Value::Notes("Key is in the well\n\n* * *\n\nBuy potions".into()));
    assert_eq!(agreed(&fav(true, 0), &agreed(&fav(false, 0), &fav(false, 0))).value, Value::Favourite(true));
}

/// The player took the star away on both, long before anything was shared.
#[test]
fn what_neither_has_doesnt_come_back() {
    let c = agreed(&fav(false, 0), &fav(false, 0));
    assert_eq!(c.value, Value::Favourite(false));
    assert_eq!(agreed(&c, &fav(false, 0)), c);
}

#[test]
fn the_later_change_wins() {
    let both = agreed(&fav(true, 0), &fav(true, 0));
    let off = both.changed(Value::Favourite(false), 1_000);
    assert_eq!(agreed(&off, &both).value, Value::Favourite(false));
    // (That PC had nothing to say yet: a change by hand counts more than what was there.)
    assert_eq!(agreed(&off, &fav(true, 0)).value, Value::Favourite(false));
    let on = off.changed(Value::Favourite(true), 1_001);
    assert_eq!(agreed(&on, &off).value, Value::Favourite(true));
    let fewer = tagged(&["a"], 500);
    assert_eq!(agreed(&fewer, &tagged(&["a", "b"], 400)), fewer, "a tag that was taken off stays off");
}

/// The clock of one PC is years ahead, or back at 1970: what the player does last still counts.
#[test]
fn a_wrong_clock_doesnt_win_for_ever() {
    let ahead = fav(false, 0).changed(Value::Favourite(true), 9_000_000_000);
    let seen = agreed(&fav(false, 0), &ahead);
    let off = seen.changed(Value::Favourite(false), 1_000);
    assert_eq!(agreed(&off, &ahead).value, Value::Favourite(false));
    let back = off.changed(Value::Favourite(true), 0);
    assert_eq!(agreed(&back, &off).value, Value::Favourite(true));
    let last = fav(true, i64::MAX).changed(Value::Favourite(false), 1);
    assert_eq!(last.at, i64::MAX, "no overflow");
}

#[test]
fn notes_written_on_both_are_both_kept() {
    let was = agreed(&note("Start", 0), &note("Start", 0));
    let here = was.changed(Value::Notes("Start\nhere".into()), 100);
    let there = was.changed(Value::Notes("Start\nthere".into()), 200);
    let c = agreed(&here, &there);
    assert_eq!(c.value, Value::Notes("Start\nthere\n\n* * *\n\nStart\nhere".into()));
    // Neither of the two comes again.
    assert_eq!(agreed(&c, &here), c);
    assert_eq!(agreed(&c, &there), c);
    // The player tidies them up, and that is what stays.
    let tidy = c.changed(Value::Notes("Start\nhere and there".into()), 300);
    for old in [&c, &here, &there, &was] {
        assert_eq!(agreed(&tidy, old), tidy);
    }
}

/// Written one after the other, with the first one there in between: nothing is kept twice.
#[test]
fn notes_that_go_on_replace_the_older_ones() {
    let write = |on: &Kept, text: &str, at| on.changed(Value::Notes(text.into()), at);
    let one = write(&note("", 0), "One", 100);
    let two = write(&agree(&note("", 0), &one), "Two", 200);
    assert_eq!(agreed(&one, &two), two);
    // (Changed twice before the other PC heard of any.)
    let later = write(&write(&two, "One more", 300), "Once more", 400);
    for old in [&one, &two] {
        assert_eq!(agreed(&later, old), later);
    }
    assert_eq!(agreed(&later, &note("Mine", 250)).value, both(&later.value, &note("Mine", 0).value));
    // (The same written on two PCs: what comes after it knows of both.)
    let twice = write(&agreed(&one, &note("One", 150)), "Three", 200);
    assert_eq!((agreed(&twice, &one), agreed(&twice, &note("One", 150))), (twice.clone(), twice.clone()));
    // Taken away, by somebody who had read them.
    let none = write(&later, "", 500);
    assert_eq!(agreed(&none, &later), none);
    // (Written often: still.)
    let often = (0..300).fold(later.clone(), |k, n| write(&k, &format!("No. {n}"), 600 + n));
    assert!(often.after.len() == MOST_AFTER && agreed(&often, &note("No. 298", 898)) == often);
    // … and one from before, which nobody had read, is kept however often that was.
    assert_eq!(agreed(&often, &note("The safe: 4711", 0)).value, both(&often.value, &note("The safe: 4711", 0).value));
}

/// One of the two had shared with another PC before, and changed things since. What the new one has is no less there.
#[test]
fn what_a_new_pc_has_stays_the_first_time() {
    let first = |a: &Kept, b: &Kept| {
        let c = agree_at_first(a, b);
        assert_eq!(c, agree_at_first(b, a));
        assert_eq!((agree(&c, a), agree(&c, b)), (c.clone(), c.clone()), "and it stays so");
        c.value
    };
    let kept = |value, at| Kept { at, ..Kept::before(value) };
    assert_eq!(first(&fav(false, 900), &fav(true, 0)), Value::Favourite(true));
    assert_eq!(first(&kept(Value::Within(false), 900), &kept(Value::Within(true), 0)), Value::Within(true));
    let status = |s| Value::Completion(Some(s));
    let done = first(&kept(status(CompletionStatus::Playing), 900), &kept(status(CompletionStatus::Completed), 0));
    assert_eq!(done, status(CompletionStatus::Completed));
    // A number is the one that was given last, unless that is none.
    let score = |n, at| kept(Value::Score(n), at);
    assert_eq!(first(&score(Some(40), 900), &score(Some(80), 0)), Value::Score(Some(40)));
    assert_eq!(first(&score(None, 900), &score(Some(80), 0)), Value::Score(Some(80)));
    // Changed on both since they shared with others: the later one, as ever.
    assert_eq!(first(&fav(false, 900), &fav(true, 800)), Value::Favourite(false));
    // Notes know what came before them.
    let read = agree(&note("", 0), &note("Old", 0)).changed(Value::Notes("New".into()), 900);
    assert_eq!(first(&read, &note("Old", 1)), Value::Notes("New".into()));
}

/// Two had it since before, and agreed. To a third one that is as old as ever.
#[test]
fn what_two_had_stays_when_a_third_comes() {
    let done = |c, at| Kept { at, ..Kept::before(Value::Completion(Some(c))) };
    let (old, new) = (done(CompletionStatus::Completed, AGREED), done(CompletionStatus::Playing, 500));
    for is in [agree_at_first(&old, &new), agree_at_first(&new, &old)] {
        assert_eq!(is.value, old.value);
    }
    assert_eq!(agree(&old, &new).value, new.value);
}

/// Of two collections that become one.
#[test]
fn a_game_is_in_one_that_was_two() {
    let place = |on, at| Kept { at, ..Kept::before(Value::Within(on)) };
    assert_eq!(in_either(&place(false, 5), &place(true, 3)), place(true, 5));
    assert_eq!(agreed(&in_either(&place(false, 5), &place(true, 3)), &place(false, 5)), place(true, 5));
}

/// Two PCs agreed on their notes and went on, before they heard of those of a third one, which was off all the time.
#[test]
fn notes_of_a_pc_that_was_off_arent_lost() {
    let old = note("", 0).changed(Value::Notes("From the tent".into()), 50);
    let one = note("", 0).changed(Value::Notes("One".into()), 100);
    let two = agree(&note("", 0), &one).changed(Value::Notes("Two".into()), 200);
    assert_eq!(agreed(&two, &old).value, both(&two.value, &old.value));
}

#[test]
fn another_kind_of_value_is_left_alone() {
    let mine = fav(true, 5);
    assert_eq!(agree(&mine, &note("x", 9)), mine);
}

/// The next number of a row that is the same in every run.
struct Dice(u64);

impl Dice {
    fn next(&mut self, sides: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % sides
    }
}

/// Three or four PCs with clocks that are wrong, changes on each, and any of them asking any other (that one doesn't
/// hear of it): once they all spoke they have the same, and nothing changes any more.
#[test]
fn all_pcs_end_up_the_same_in_whatever_order_they_speak() {
    for run in 0..4_000 {
        let mut dice = Dice(run);
        let made = |dice: &mut Dice| {
            let n = dice.next(4);
            match run % 5 {
                0 => Value::Favourite(n.is_multiple_of(2)),
                1 => Value::Tags(["a", "B", "b", "c"][..n as usize].iter().rev().map(|t| t.to_string()).collect()),
                2 => Value::Notes(["", "Boss", "Boss: fire", "Key"][n as usize].into()),
                3 => Value::Score([None, Some(3), Some(70), Some(90)][n as usize]),
                _ => Value::Completion(n.checked_sub(1).map(|n| CompletionStatus::ALL[n as usize * 2])),
            }
        };
        let mut pcs: Vec<Kept> = (0..3 + run % 2).map(|_| Kept::before(made(&mut dice))).collect();
        let count = pcs.len() as u64;
        let ask = |pcs: &mut Vec<Kept>, a: usize, b: usize| {
            let now = agree(&pcs[a], &pcs[b]);
            now != std::mem::replace(&mut pcs[a], now.clone())
        };
        for step in 0..dice.next(30) as i64 {
            let (a, b) = (dice.next(count) as usize, dice.next(count) as usize);
            if a == b {
                let wrong = a as i64 * 40;
                pcs[a] = pcs[a].changed(made(&mut dice), step * 10 + wrong);
            } else {
                ask(&mut pcs, a, b);
            }
        }
        let round = |pcs: &mut Vec<_>| {
            let pairs =
                (0..count as usize).flat_map(|a| (0..count as usize).map(move |b| (a, b))).filter(|(a, b)| a != b);
            pairs.filter(|(a, b)| ask(pcs, *a, *b)).count()
        };
        let rounds = (0..10).take_while(|_| round(&mut pcs) > 0).count();
        assert!(rounds <= 3, "run {run}: {rounds} rounds, {pcs:?}");
        assert!(pcs.iter().all(|p| *p == pcs[0]), "run {run}: {pcs:?}");
    }
}
