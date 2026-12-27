# Text block, version 1
One packed block of 0 to 2^24 - 2 bytes. Numbers in the head are 4 bytes, lowest first. Everything is whole numbers; `>>` rounds down, also below zero. log2 is rounded down.
What does not fit is damage: a number out of the range given here, bytes that are missing or left over, a wrong length or checksum. A reader may notice it only by the checksum.

**Head,** 10 bytes: version (1 byte, 1), kind (1 byte), length N of the original, CRC-32 of the original (as in zip). Then by kind:
- 0, stored: the N bytes.
- 1, sorted: one *sorted text* of N bytes.
- 2, repeats: length of the list, the list, length M (at most N) of the text without repeats, then a *sorted text* of M bytes.
  The list is triples of numbers P, L, B, each 7 bits a byte, lowest first, top bit set if more follow, at most 4 bytes. For each triple copy P letters from the text, then L letters that begin B back in the result, one after the other (they may overlap; B is at least 1 and at most what is written so far). After the list copy the rest of the text. The result has exactly N bytes.

**Sorted text of n bytes** (nothing at all if n = 0):
1. `step` = 1024, doubled until 32 * step >= n. Then n / step, rounded up, starting rows of 4 bytes each, from 1 to n.
2. K - 1 (1 byte), then the K letters in the order in which they first appear in the sorted column.
3. The answers of the range coder, to the end of the block. They give the sorted column S of n bytes.

**Sorting backwards.** Add an end mark lower than every letter to the text and sort all its endings; row 0 is the end mark alone. S holds for each row the letter before that ending, without the row whose ending is the whole text; that row is the first starting row, G. So byte i of S (from 0) belongs to row i if i < G, else to row i + 1. The rows, first by letter, then by i, get the numbers 1, 2, 3 ...: number j has letter c(j) and leads to row t(j), the row of its byte. The text from place k * step on: j = starting row k; write c(j); j = t(j); and so on, up to the next starting place or n.

**Range coder.** `code` = first 8 bytes, highest first; `range` = 2^64 - 1. For a question with chance p (of 65536) for the answer 1: if range < 2^32, multiply range by 2^32, and code by 2^32 plus the next 4 bytes, highest first. one = (range >> 16) * p. If code < one: answer 1, range = one. Else answer 0, code and range less by one. The filling up comes before a question, never after the last one; then exactly all bytes have been taken.

**Runs.** The list holds the K letters. Until n bytes are written: c = first letter of the list; read its rank r, then its run length u; write c u times; take c out of the list and put it back so that r letters stand before it. r is 1 to K - 1; with K = 1 it is asked too, is always 1, and the list stays as it is.
For who writes: r is the number of other letters whose next run comes before the next run of c, at least 1. A letter that does not come again goes right behind all that do.

**One question** (kind of six; three counters s, c, a; all counters start at 32768): p = (s*Ws + c*Wc + a*Wa) >> 5. After the answer each counter x becomes x + ((goal - x) * rate >> 16), with goal 65512 after a 1, 24 after a 0.

| kind | rates s, c, a | weights s, c, a |
|---|---|---|
| 0 rank is not 1 | 1706, 4666, 20328 | 13, 17, 2 |
| 1 rank size | 1023, 4840, 20325 | 5, 22, 5 |
| 2 rank detail | 602, 2417, 9995 | 8, 17, 7 |
| 3 run is not 1 | 1552, 3960, 10909 | 14, 17, 1 |
| 4 run size | 2384, 5783, 12533 | 11, 15, 6 |
| 5 run detail | 426, 3196, 2437 | 16, 8, 8 |

Every kind has its own counters: s[state][node], c[letter][node], a[node]. Kept beside them, all 0 at first: for each letter c two small numbers, hr and hu; for all together `ranks` and `runs`, of which only the lowest 6 and 4 bits are ever used.
In both parts below c is the letter whose run it is, also in c[letter][node].

**Rank.** state = min(hr, 7) + 8 * (ranks mod 64) + 512 * (runs mod 4).
Kind 0, node 0: answer 0 means r = 1, e = 0. Otherwise e = 1, and while e < log2(max(K, 2) - 1): kind 1, node e; on answer 1 add one to e, on 0 stop. Then r = 1, and e times: kind 2, node 2^e + r - 1, with its own state (hr before this rank, mod 8) + 8 * (ranks mod 8); r = 2r + answer.
Then hr = e; ranks = 4 * ranks + min(r - 1, 3).

**Run.** state = (hu mod 8) + 8 * min(r - 1, 7) + 64 * (runs mod 16), with r and `runs` as they are now.
Kind 3, node 0: answer 0 means u = 1, hu = (hu + 2) >> 2, runs = 2 * runs + 1. Otherwise e = 1, and while e < 24: kind 4, node e; on 1 add one to e, on 0 stop. Then u = 1, and for i = e - 1 down to 0: kind 5, node 64 * min(e, 15) + (u if e - 1 - i < 5, else 32 + i), with the state (hu before this run, mod 8); u = 2u + answer.
Then hu = (hu + 3e + 3) >> 2; runs = 2 * runs + (1 if u < 3, else 0).
A run that goes past n is an error.
