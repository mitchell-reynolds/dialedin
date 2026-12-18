//! Two orders of the same songs.
//!
//! Spotify decides what plays next, and reports it as a list of upcoming
//! songs. dialedin shows that list, and near the end of a block wants the songs
//! after the next one in another order (see `landing::fit`). So the engine
//! keeps two lists: Spotify's own, and the *lineup*, which holds the same
//! songs in the order dialedin wants. They differ only until the engine hands
//! Spotify the lineup at the next change of song.
//!
//! Each time Spotify reports its list again, the functions here work out what
//! happened to it, so the lineup keeps its order through everything that is
//! not a real change. Both are pure.

use crate::spotify::Track;

/// How Spotify's fresh list of upcoming songs relates to the one known before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// The same songs in the same order, as far as both lists go.
    Same,
    /// The same, with this many songs put in by hand ("add to queue"). They
    /// play after the songs that were queued before, and before everything else.
    Queued(usize),
    /// Anything else: another playlist, a new shuffle, a jump.
    Different,
}

/// More songs than this are not queued between two looks at the list.
const MAX_QUEUED_AT_ONCE: usize = 5;
/// This many songs have to line up before a shift counts as songs queued.
const OVERLAP: usize = 3;

fn agree(a: &[Track], b: &[Track]) -> bool {
    a.iter().zip(b).all(|(x, y)| x.uri == y.uri)
}

/// Compare `fresh` with `old`, of which the first `queued` songs were put
/// there by hand.
pub fn relate(old: &[Track], fresh: &[Track], queued: usize) -> Change {
    if agree(old, fresh) {
        return Change::Same;
    }
    if queued < old.len() && queued <= fresh.len() && agree(&old[..queued], &fresh[..queued]) {
        let rest = &old[queued..];
        for k in 1..=MAX_QUEUED_AT_ONCE.min(fresh.len() - queued) {
            let shifted = &fresh[queued + k..];
            if shifted.len().min(rest.len()) >= OVERLAP.min(rest.len()) && agree(rest, shifted) {
                return Change::Queued(k);
            }
        }
    }
    Change::Different
}

/// The songs of `actual` in the order dialedin wants them: the first `fixed`
/// as `actual` has them, since those cannot move, and the others in the order
/// `wanted` has them. Songs that `wanted` does not know come last, as `actual`
/// has them; songs that are gone from `actual` are dropped. A song that is in
/// a list twice counts twice.
pub fn rebase(wanted: &[Track], actual: &[Track], fixed: usize) -> Vec<Track> {
    let (head, tail) = actual.split_at(fixed.min(actual.len()));
    let take = |from: &mut Vec<Option<&Track>>, uri: &str| -> Option<Track> {
        from.iter_mut().find(|s| s.is_some_and(|t| t.uri == uri))?.take().cloned()
    };
    let mut placed: Vec<Option<&Track>> = head.iter().map(Some).collect();
    let mut left: Vec<Option<&Track>> = tail.iter().map(Some).collect();
    let mut out = head.to_vec();
    for w in wanted {
        // A fixed song already has its place.
        if take(&mut placed, &w.uri).is_none() {
            out.extend(take(&mut left, &w.uri));
        }
    }
    out.extend(left.into_iter().flatten().cloned());
    out
}

/// Whether the two lists name the same songs in the same order.
pub fn same_songs(a: &[Track], b: &[Track]) -> bool {
    a.len() == b.len() && agree(a, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn songs(names: &str) -> Vec<Track> {
        names
            .split_whitespace()
            .map(|n| Track {
                uri: format!("spotify:track:{n}"),
                id: n.to_string(),
                name: n.to_string(),
                artists: Vec::new(),
                album: None,
                duration_ms: 200_000,
                image_url: None,
                explicit: false,
                playable: true,
            })
            .collect()
    }

    fn names(list: &[Track]) -> String {
        list.iter().map(|t| t.id.as_str()).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn a_list_that_only_grew_or_shrank_at_the_end_is_the_same() {
        assert_eq!(relate(&songs("a b c"), &songs("a b c"), 0), Change::Same);
        assert_eq!(relate(&songs("a b c"), &songs("a b c d e"), 0), Change::Same);
        assert_eq!(relate(&songs("a b c"), &songs("a b"), 0), Change::Same);
        assert_eq!(relate(&[], &songs("a b"), 0), Change::Same);
    }

    #[test]
    fn queued_songs_are_told_from_a_new_order() {
        // One song queued, then a second one behind it.
        assert_eq!(relate(&songs("a b c d"), &songs("x a b c d"), 0), Change::Queued(1));
        assert_eq!(relate(&songs("x a b c d"), &songs("x y a b c d"), 1), Change::Queued(1));
        assert_eq!(relate(&songs("a b c d"), &songs("x y a b c"), 0), Change::Queued(2));
        // A reshuffle is not that, even when one song happens to line up.
        assert_eq!(relate(&songs("a b c d"), &songs("c a d b"), 0), Change::Different);
        assert_eq!(relate(&songs("a b c d"), &songs("d c b a"), 0), Change::Different);
        // Nor is another playlist.
        assert_eq!(relate(&songs("a b c d"), &songs("p q r s"), 0), Change::Different);
        // A queued song that was skipped past: the rest moved up, which is a jump.
        assert_eq!(relate(&songs("x a b c"), &songs("b c d e"), 1), Change::Different);
    }

    #[test]
    fn rebase_keeps_the_wanted_order_for_the_songs_that_are_left() {
        let wanted = songs("a d c b e");
        assert_eq!(names(&rebase(&wanted, &songs("a b c d e f g"), 1)), "a d c b e f g");
        assert_eq!(names(&rebase(&wanted, &songs("b c d"), 0)), "d c b");
        assert_eq!(names(&rebase(&[], &songs("a b"), 1)), "a b");
        // A short playlist that loops shows its songs twice.
        assert_eq!(names(&rebase(&songs("b a"), &songs("a b a b"), 0)), "b a a b");
        assert_eq!(names(&rebase(&songs("a c b a"), &songs("a b a c"), 1)), "a c b a");
    }

    #[test]
    fn the_songs_that_cannot_move_stay_where_spotify_has_them() {
        // Spotify went on to "b" where "d" was wanted next: "b" is next.
        assert_eq!(names(&rebase(&songs("d e b c"), &songs("b c d e"), 1)), "b d e c");
        // A song queued by hand, and the next song behind it.
        assert_eq!(names(&rebase(&songs("a d c b"), &songs("x a b c d"), 2)), "x a d c b");
        assert_eq!(names(&rebase(&songs("a d c b"), &songs("a b"), 9)), "a b");
    }
}
