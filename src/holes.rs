//! What is lost of a file if some of its blocks cannot be read, and what is good. The index knows how many lines every piece has, so this is known without the bad block.
//! Files of text are counted in lines, from 1, all others in bytes, from 0; the first and the last of a stretch both belong to it.
use crate::{format::*, out::Obj, transform::Class, util::*, walk::is_text};
use std::collections::HashMap;

/// `all`: lines or bytes of the file. `lost`: stretches of them, from the front, that do not touch. `newer`: nothing is damaged, but a later glasspack is needed. `named`: the first line may name the columns.
pub struct Hurt { pub entry: usize, pub newer: bool, pub lines: bool, pub all: u64, pub lost: Vec<(u64, u64)>, named: bool }
/// `bad`: blocks that cannot be read; true: for want of a newer glasspack.
pub fn hurt(ix: &Index, i: usize, bad: &HashMap<u32, bool>) -> Hurt {
    let e = &ix.entries[i]; let lines = is_text(e.kind); let all = if lines { ix.all_lines(e) } else { e.size }; let (mut lost, mut at, mut newer): (Vec<(u64, u64)>, _, _) = (vec![], lines as u64, true); let mut any = false;
    for p in ix.pieces(e).iter().filter(|p| p.len > 0) {
        // a line that is only partly in the bad block is lost whole
        let next = at + if lines { p.lines as u64 } else { p.len as u64 }; let last = if lines && p.open { next } else { next - 1 };
        if let Some(n) = bad.get(&p.block) { any = true; newer &= *n; match lost.last_mut() { Some(l) if l.1 + 1 >= at => l.1 = l.1.max(last), _ => lost.push((at, last)) } } at = next;
    }
    if !any { newer = false; lost = vec![(lines as u64, (all + lines as u64).saturating_sub(1))] } // every block is right, and yet the checksum of the file is not: no part of it is sure
    Hurt { entry: i, newer, lines, all, named: matches!(e.kind, Kind::File(Class::Delimited(_))), lost }
}
impl Hurt {
    /// The stretches between those that are lost.
    pub fn good(&self) -> Vec<(u64, u64)> { let (mut v, mut at) = (vec![], self.lines as u64); for &(a, b) in &self.lost { if a > at { v.push((at, a - 1)) } at = b + 1 } if at < self.all + self.lines as u64 { v.push((at, self.all + self.lines as u64 - 1)) } v }
    /// Good lines among those from `from` to `to`, the longest stretch; if there are none, up to ten just before, or after.
    pub fn near(&self, from: u64, to: u64) -> Option<(u64, u64)> {
        if !self.lines { return None } let good = self.good(); let within = good.iter().map(|g| (g.0.max(from), g.1.min(to))).filter(|x| x.0 <= x.1).max_by_key(|x| x.1 - x.0);
        within.or_else(|| good.iter().rev().find(|g| g.1 < from).map(|g| (g.0.max(g.1.saturating_sub(9)), g.1))).or_else(|| good.iter().find(|g| g.0 > to).map(|g| (g.0, g.1.min(g.0 + 9))))
    }
    /// `lines 5 to 9 and 12 of 40`
    fn places(&self) -> String {
        let one = |&(a, b): &(u64, u64)| if a == b { a.to_string() } else { format!("{a} to {b}") }; let n = self.lost.len(); let mut v: Vec<String> = self.lost.iter().take(3).map(one).collect(); if n > 3 { v.push(if n == 4 { "one more stretch".into() } else { format!("{} more stretches", n - 3) }) }
        let last = v.pop().unwrap_or_default(); let single = matches!(self.lost[..], [(a, b)] if a == b); format!("{}{} {}{}{last} of {}", if self.lines { "line" } else { "byte" }, if single { "" } else { "s" }, v.join(", "), if v.is_empty() { "" } else { " and " }, self.all)
    }
    fn head(&self) -> &'static str { if self.named && self.lost.first().is_some_and(|l| l.0 == 1) { "; the first line, where the names of the columns stand, is not there" } else { "" } }
    pub fn text(&self) -> String {
        let gone = if self.newer { "cannot be read" } else { "lost" }; if self.good().is_empty() { return (if self.newer { "none of it can be read" } else { "all of it is lost" }).into() } let single = matches!(self.lost[..], [(a, b)] if a == b);
        format!("{} {}{gone}, the others are good{}", self.places(), if self.newer { "" } else if single { "is " } else { "are " }, self.head())
    }
    /// The same of the file that `unpack --partial` made.
    pub fn partial(&self) -> String { if self.lines { format!("without {}{}", self.places(), self.head()) } else { format!("zeros in place of {}", self.places()) } }
    pub fn json(&self, j: &mut Obj) {
        j.raw("ok", "false"); if self.newer { j.raw("newer", "true"); } j.num(if self.lines { "lines" } else { "bytes" }, self.all);
        let list = |v: &[(u64, u64)]| format!("[{}]", v.iter().map(|x| format!("[{},{}]", x.0, x.1)).collect::<Vec<_>>().join(",")); j.raw("lost", &list(&self.lost)).raw("good", &list(&self.good()));
    }
}
/// `damaged: app.log  lines 5 to 9 of 40 are lost, the others are good`, one line for each, with names in a column.
pub fn table(ix: &Index, v: &[Hurt]) -> Vec<(String, Vec<u8>, String)> {
    let name = |h: &Hurt| ix.path(&ix.entries[h.entry]).to_vec(); let wide = v.iter().map(|h| name(h).len()).max().unwrap_or(0).min(40);
    v.iter().map(|h| { let n = name(h); let gap = " ".repeat(wide.saturating_sub(n.len()) + 2); (if h.newer { "needs a newer glasspack: " } else { "damaged: " }.into(), n, gap + &h.text()) }).collect()
}
/// A command that shows the longest good part of one of these files.
pub fn example<'h>(ix: &Index, archive: &std::path::Path, v: impl Iterator<Item = &'h Hurt>) -> Option<String> {
    let (h, x) = v.filter(|h| h.lines).filter_map(|h| Some((h, h.good().into_iter().max_by_key(|x| x.1 - x.0)?))).max_by_key(|x| x.1 .1 - x.1 .0)?; command(ix, archive, h, x)
}
/// The command that shows these lines; none if the name cannot be written on a screen.
pub fn command(ix: &Index, archive: &std::path::Path, h: &Hurt, (a, b): (u64, u64)) -> Option<String> {
    let n = std::str::from_utf8(ix.path(&ix.entries[h.entry])).ok().filter(|n| !n.contains(harmful))?;
    Some(format!("glass slice {} {} -L {a}:{b}", shell(archive), on_disk(std::path::Path::new(n))))
}
/// `3 of 6 files are damaged, the other 3 are good`; and how many need a newer glasspack.
pub fn count_of(v: &[Hurt], all: usize) -> String {
    let newer = v.iter().filter(|h| h.newer).count(); let bad = v.len() - newer; let are = |n: usize, one: &str, more: &str| format!("{n} of {} {}", count(all as u64, "file"), if n == 1 { one } else { more }); let mut t = vec![];
    if bad > 0 { t.push(are(bad, "is damaged", "are damaged")) } if newer > 0 { t.push(are(newer, "needs a newer glasspack", "need a newer glasspack")) }
    match all - v.len() { 0 => {} 1 => t.push("the other one is good".into()), n => t.push(format!("the other {n} are good")) } t.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    fn h(lines: bool, all: u64, lost: &[(u64, u64)]) -> Hurt { Hurt { entry: 0, newer: false, lines, all, lost: lost.to_vec(), named: true } }
    #[test] fn stretches() {
        let x = h(true, 40, &[(5, 9), (12, 12)]); assert_eq!(x.good(), [(1, 4), (10, 11), (13, 40)]); assert_eq!(x.text(), "lines 5 to 9 and 12 of 40 are lost, the others are good");
        let x = h(true, 40, &[(1, 1)]); assert_eq!(x.good(), [(2, 40)]); assert_eq!(x.text(), "line 1 of 40 is lost, the others are good; the first line, where the names of the columns stand, is not there"); assert_eq!(h(true, 3, &[(1, 3)]).text(), "all of it is lost");
        let x = h(false, 10, &[(0, 3), (5, 6), (8, 8), (9, 9)]); assert_eq!(x.good(), [(4, 4), (7, 7)]); assert_eq!(x.partial(), "zeros in place of bytes 0 to 3, 5 to 6, 8 and one more stretch of 10"); assert!(h(false, 10, &[(0, 9)]).good().is_empty());
    }
}
