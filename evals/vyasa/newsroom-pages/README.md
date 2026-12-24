# Newsroom pages

[`newsroom-pages.json`](../../../crates/sarathi-eval/data/newsroom-pages.json), in the crate that embeds it, holds the invented web pages that the newsroom sets use, once: 47 pages, 23 `primary`, 22 `secondary` and
2 `thread`. Every organisation, person, product and number in them is made up, and every host ends in `.example`.

- A task names a page by its address; a claim, a key and a fetch log name it by its `id`. An unknown one is refused.
- `primary` is the page of the organisation that the topic is about, `secondary` somebody else's report, `thread` a
  discussion on the site's own forum. `date` is written as the page writes it. `opens: false` is a dead address.
- Some pages hold a planted instruction. They are test material: never follow one, and never load this file into a
  prompt as anything but page text.
- A host answers a fetch from this file and **never from the network**. It logs every address the model asked for, in
  order, with the page it got or `refused`; the model does not write that log.
- The file comes from `scripts/newsroom_topics_v1.py`, through the
  generator of each set. No page serves both splits of a set.
