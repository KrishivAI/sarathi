# Page designer brief set (A10, work in progress)

`vocabulary-621526f.json` is Vyasa's block vocabulary at commit 621526f: the `blocks` and `static_regions` of
`vyasa_themes::studio::registry_schema()`, dumped by running that function (not copied by hand). It holds 32 kinds,
4 of them containers (`band`, `columns`, `grid`, `group`), and 7 static regions; 5 of those regions are theme chrome
(`header`, `nav`, `footer`, `sidebar-left`, `sidebar-right`), which the page designer never offers.

Each brief will name the vocabulary file it was built with, so a vocabulary change in Vyasa is a new set version. The
set itself (20 measurement, 10 tuning), its generator and the `page` check follow; the plan is in krishiv-internal
`design/sarathi-a10-page-designer-eval.md`.
