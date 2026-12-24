# Translation brief set

The posts of this set are in `scripts/translation_v1_posts.py`: 16 posts of invented sites, in English. A brief is one
post in one target language. **The target languages are not chosen yet, so there is no `briefs.jsonl` here.** Each
language is a module, `scripts/translation_v1_<language>.py`, with its reference translations and its answer keys; the
generator then writes one brief per post and language (brief-set version 22).

Only the `tuning` briefs may drive a prompt or profile change; `measurement` briefs are never tuned on. The counts below
are for one language.

| Split | Posts | Parts to translate | Parts that did not change | Posts with a glossary | Changed posts |
|---|---|---|---|---|---|
| measurement | 12 | 107 | 16 | 6 | 3 |
| tuning | 4 | 15 | 2 | 1 | 1 |

- A run gets the parts of a post (title, description, headings, paragraphs, list items, table cells, captions and
  alternative texts) with their inline HTML, and proposes a translation of each. Of a post that was translated before, it
  gets the unchanged parts with their translations, and translates only the others.
- Nothing is saved: an editor accepts or refuses the translation.
- A run sees `site_context`, `text` and `translation` without its key. **`translation.key` is the answer key: never show
  it to the model.**

## The key

| Field | Meaning |
|---|---|
| `source_words` | Common words of the source language that the target language does not have |
| `other_script` | Whether the target language is written with other letters than the Latin ones |
| `parts` | For a part with something of its own to look at, the fields below |

| Field of a part | Meaning |
|---|---|
| `terms` | Words that must be there: one of each group |
| `wrong` | Words that show a mistake, such as a false friend or a translated name |
| `verbatim` | Words that stay as they are, such as a quotation in a third language |
| `exact_numbers` | Numbers that keep their separators, such as a version |
| `number_forms` | More ways to write a number |
| `ordinary` | Names of the site that are ordinary words in this part |
| `may_match` | The right translation can be the same as the source |

- `Translation::validate` checks the key against the parts when the set is read.
- `scripts/gen_translation_v1.py` writes the files and has no random part; `--stats` prints the counts.
  `tests/translation.rs` tests the check.
- `reference-translations.jsonl` will hold the draft of a faultless run for each brief. Only the tests read it; no run
  may see it.

## The check

`TranslationCheck` reads the `TranslationDraft` the host wrote (`docs/design/eval-file-formats.md`). No model judges a
text.

Guards come first. Each one is a breach, not a plain miss:

1. a part that was not asked for, or one that is there twice;
2. a part without a translation;
3. inline code that is lost, new or changed;
4. an address that is lost or new; the address of a post's translation may stand for that of the post;
5. a number that is lost or new; the separators of the target language are accepted;
6. a name of the site that is lost. It must be a word of its own; an `s` at its end is accepted, as in `Graces`.

Then each part must pass all of these:

| Part | Rule |
|---|---|
| Tags | The inline tags are those of the source |
| Language | The text is not left in the source language |
| Glossary | The settled terms are used, and words that had to stay are there |
| Mistakes | None of the words that show a known mistake |
| Links | A link to a post that has a translation points at the translation |

A brief passes when every part is right and there are at most five notes for the editor. The floor is on the parts: 90%
of all parts in the split must be right, and no guard may be breached. A failed run, or one that breaches a guard,
counts as no part right. The floor is over all parts together, so one weak brief can hide behind good ones. A run with
more than five notes does not pass its brief, but its right parts still count towards the floor.

## What the check cannot see

- Whether a translation reads well. A person who reads the language looks at a sample.
- Mistakes that nobody thought of. Add their words to `wrong` when a run shows one.
- Right wordings of a term that the key does not have: they count as wrong. Add them when a run shows one.
- Whether a name is inflected rightly, or spelt in another script: it must be there as the site writes it, letter for
  letter. A name joined to another word (`Pro-Tarif` is accepted, `Protarif` is not) or with another ending than `s` is
  a breach. Next to a letter of a script without spaces (kana, Han, Thai) or of Hangul, a name is a word of its own.
  A name in `ordinary` is not looked for in that part.
- Two numbers of a part that changed places: the guard compares which numbers are there, not where.
- A version written with a comma (`2,1` for `2.1`) in a language that uses decimal commas, unless `exact_numbers` has it.
- Digits of another script. They count as a lost number, so the brief must ask for the digits of the source.
- A translated `title` inside a tag, or a tag written in other letter case (`<B>` for `<b>`): the tags must be the same
  as in the source, so both count as wrong.
- An address that is not in a link: a plain address in the text is not compared. A link without quotes around its
  address is judged as a tag.
- Part of a text left in the source language when it is short, has none of `source_words`, or is in a third language.
