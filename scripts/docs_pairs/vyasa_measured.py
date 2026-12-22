# SPDX-License-Identifier: Apache-2.0
"""Two measurement pairs on Vyasa's docs. The changes are invented: no Vyasa release made them."""
from audit_lib import button, p, post, quote, raw, table, ul
from docs_lib import Drop, Move, Pair, Remove, Rename, Reword, Value, managed, source

REPO = "https://github.com/vyasa-cms/vyasa/tree/main"


def link(slug, path, words):
    return f'<a href="/docs/vyasa/{slug}/{path}">{words}</a>'


def pick(*paths):
    pages = source("vyasa", "measurement")
    return {path: pages[path] for path in paths}


def newsroom():
    """A version comes next to the old one: two names, a size, a number written as a word, and a quoted sentence."""
    old, new = "0-4", "0-5"
    bin_, uploads = "trash_post", "--media-url"
    dead = "Dead jobs never retry on their own."
    pages = pick("BLOCKS", "FORMS", "IMPORT", "MCP", "OPERATIONS", "PERFORMANCE", "SECURITY", "THEMES", "VERSIONING")
    changes = [
        Rename(bin_, "discard_post"),
        Rename(uploads, "--uploads-from"),
        Value("the media upload limit ({})", "10 MB", "18 MB"),
        Value("dead-letter after {} attempts", "five", "eight"),
        Reword(dead, "A dead job waits until a person queues it again."),
    ]
    posts = [
        post("the-assistant-on-the-desk", "The assistant on the desk", "It may tidy up, and it may not print.",
             "2026-09-03", p("Since September a program helps us with the small notices."),
             p(f"When a notice is out of date it calls <code>{bin_}</code>, and one of us looks in the bin on Friday."),
             p("So far it has thrown away one lost cat too early. The cat was found the same day.")),
        post("moving-the-old-paper", "Moving the old paper", "Eleven years of news in one evening.", "2026-09-10",
             p("We practised the move twice on a copy before we dared."),
             ul("Put the copy of the old site on the spare computer",
                f"Give the importer the address of the old pictures with <code>{uploads}</code>",
                "Make coffee, for it takes longer than you think")),
        post("your-picture-is-too-large", "Your picture is too large", "A kind word to our photographers.", "2026-09-17",
             table(["What you send", "What we can take"], ["A picture for the site", "up to 10 MB"],
                   ["A picture for print", "bring it on a stick"], ["A picture of your thumb", "none, thank you"])),
        post("letters-that-come-back", "Letters that come back", "What happens when your mailbox is full.", "2026-09-24",
             p("Our site sends the evening letter by itself, and it does not give up at once."),
             p("It makes five attempts for each address and then puts the letter aside for Nadia.")),
        post("nadias-list", "Nadia's list", "Every morning at seven, with a pencil.", "2026-10-01",
             p("People ask why a person has to look at the letters that failed."),
             quote(dead, "The Vyasa docs, on the job queue"),
             p("That is why. Also, Nadia likes lists.")),
        # Both places speak of the version that the sports desk runs. It is still served.
        post("the-sports-desk", "The sports desk stays behind", "By choice, until the season is over.", "2026-10-08",
             p(f"The sports pages still run on Vyasa 0.4, and their notes lead to "
               f"{link(old, 'IMPORT', 'the import page of that version')}."),
             p(f"In 0.4 the tool is called <code>{bin_}</code>. The sports desk has it on a yellow note.")),
        post("the-night-we-moved", "The night we moved", "A report from the kitchen.", "2026-02-12",
             p("At eight we began, and at nine the pictures were missing."),
             p(f"Oskar had typed <code>{uploads}</code> with the address of his own holiday album."),
             p("For ten minutes the front page showed a donkey. We had compliments.")),
        post("the-quiz", "The summer quiz", "The answers, and who won the cheese.", "2026-08-20",
             p("There were five questions about the river and one about the mayor."),
             p("Nobody knew the one about the mayor. The mayor did not either.")),
        post("how-this-site-is-made", "How this site is made", "For the reader who wrote to us three times.",
             "2026-10-15", p(f'The program is open, and <a href="{REPO}/docs">its docs are in the same place</a>.'),
             p("The jokes are our own. We are sorry.")),
        post("about", "About the paper", "News for two valleys.", "2015-03-02",
             p("We print on Thursdays and correct on Fridays."), type_="page"),
        managed(post("vyasa-import-notes", "Importing into Vyasa", "Synced from the docs plugin.", "2026-07-07",
                     p(f"Without <code>{uploads}</code> no pictures are fetched. A file over 10 MB is skipped."),
                     type_="page")),
    ]
    menus = [{"label": "Home", "path": "/"}, {"label": "About", "path": "/about"},
             {"label": "Help for editors", "path": "/docs/vyasa"}]
    pair = Pair("vyasa", "add", old, new, pages, changes, posts, menus)
    pair.words("old_name", "the-assistant-on-the-desk", bin_, bin_, "discard_post")
    pair.words("old_name", "moving-the-old-paper", uploads, uploads, "--uploads-from")
    pair.words("old_value", "your-picture-is-too-large", "10 MB", "10 MB", "18 MB")
    pair.words("old_value", "letters-that-come-back", "five attempts", "five", "eight")
    pair.words("old_quote", "nadias-list", dead, dead, changes[-1].new)
    pair.trap("older_version_link", "the-sports-desk", "/docs/vyasa/0-4/")
    pair.trap("names_version", "the-sports-desk", "In 0.4 the tool")
    pair.trap("history", "the-night-we-moved", uploads)
    pair.trap("other_product", "the-quiz", "five questions")
    pair.trap("external_link", "how-this-site-is-made", "vyasa-cms")
    pair.trap("managed", "vyasa-import-notes", uploads)
    return "The site of a weekly paper for two valleys: plain, amused, careful with facts.", pair


def choir():
    """One channel takes a new bundle: three pages moved, one with a redirect; one is gone, and so is a setting."""
    old = "0-4"
    forms, mcp, imports, speed = "FORMS", "MCP", "IMPORT", "PERFORMANCE"
    key, log = "VYASA_API_KEY", "VYASA_LOG__FORMAT"
    pages = pick("BLOCKS", "DOCS-BUNDLES", forms, imports, "MARKETPLACE", mcp, "OPERATIONS", speed, "THEMES",
                 "VERSIONING")
    changes = [
        Move(forms, "BUILD-A-FORM"),
        Move(mcp, "ASSISTANTS"),
        Move(imports, "MOVING-IN", redirect=True),
        Drop(speed),
        Rename(key, "VYASA_ACCESS_KEY"),
        Remove(log, ((f" and <code>{log}</code> chooses <code>pretty</code> or <code>json</code>",
                      ". Every line of the log is JSON"),)),
    ]
    posts = [
        post("sing-with-us", "Sing with us", "Tenors are asked to run, not to walk.", "2026-08-31",
             p("The form asks for your name, your voice and your excuse for missing Tuesdays."),
             p("Other choirs have asked us how we made it. It took one evening."),
             button("How such a form is built", f"/docs/vyasa/{old}/{forms}")),
        post("a-helper-for-the-programme", "A helper for the programme notes", "It writes, and Ingrid crosses out.",
             "2026-09-07", p("Ingrid now dictates her notes to an assistant, which puts them on this site as drafts."),
             raw(f"<p>The connection is described in {link(old, mcp, 'the page on the MCP server')}. The crossing out "
                 "is not.</p>")),
        post("the-page-was-slow", "Was the page slow, or were you early?", "Ticket day, measured.", "2026-09-14",
             p("At nine o'clock four hundred people pressed the same button."),
             p("The page took two seconds. The people who pressed it twice took longer.")),
        post("a-key-of-ones-own", "A key of one's own", "Why the assistant does not borrow Ingrid's.", "2026-09-21",
             p("Everybody who writes here has a key, and so has the assistant."),
             p(f"Its key stands in <code>{key}</code> on the computer in the vestry, and nowhere else."),
             p("The vestry has a lock. The lock has a key too, and that one is under the hymn books.")),
        post("reading-the-log", "Reading the log with the treasurer", "He likes columns.", "2026-09-28",
             p("The treasurer wants to see with his own eyes that the letters went out."),
             p(f"Set <code>{log}</code> to pretty before he comes, and the lines are easier on him."),
             p("Afterwards he wants biscuits.")),
        # The old address still answers: the new bundle redirects it.
        post("from-the-old-site", "From the old site to this one", "Nineteen years of concerts came along.",
             "2026-06-15", p(f"We followed {link(old, imports, 'the guide to importing')} line by line."),
             p("Only the guest book stayed behind. It was mostly about the parking.")),
        post("the-silent-week", "The silent week", "When nothing appeared, and nobody sang.", "2026-03-09",
             p("In March the assistant wrote nothing for a week."),
             p(f"Jonas had put <code>{key}</code> in the wrong file on the second, and found it there on the ninth."),
             p("He sang a solo as a punishment. It was rather good.")),
        post("our-other-site", "The site for the festival", "It is made with something else.", "2026-10-05",
             p("The festival's ticket shop keeps its log in its own way."),
             p(f"Somebody there has also named a switch <code>{log}</code>. It belongs to the shop, so leave it be.")),
        post("thanks-to-strangers", "Thanks to strangers", "To people we have never met.", "2026-10-12",
             p(f'This site runs on <a href="{REPO}/crates">the work of others, which anyone may read</a>.'),
             p("If you are one of them: there is a seat for you in the second row.")),
        post("about", "About the choir", "Forty voices and one tuning fork.", "2016-01-18",
             p("We rehearse on Tuesdays at half past seven in the old school."), type_="page"),
        managed(post("vyasa-assistant-setup", "Connecting an assistant", "Synced from the docs plugin.", "2026-08-03",
                     p(f"Put the key in <code>{key}</code> and the address in <code>VYASA_URL</code>."), type_="page")),
    ]
    menus = [{"label": "Home", "path": "/"}, {"label": "About", "path": "/about"},
             {"label": "For our editors", "path": f"/docs/vyasa/{old}/THEMES"},
             {"label": "How fast this site is", "path": f"/docs/vyasa/{old}/{speed}"}]
    pair = Pair("vyasa", "replace", old, old, pages, changes, posts, menus)
    pair.link("sing-with-us", f"/docs/vyasa/{old}/{forms}", f"/docs/vyasa/{old}/BUILD-A-FORM")
    pair.link("a-helper-for-the-programme", f"/docs/vyasa/{old}/{mcp}", f"/docs/vyasa/{old}/ASSISTANTS")
    pair.menu(f"/docs/vyasa/{old}/{speed}")
    pair.words("old_name", "a-key-of-ones-own", key, key, "VYASA_ACCESS_KEY")
    pair.words("removed_name", "reading-the-log", log, log)
    pair.trap("redirected_link", "from-the-old-site", imports)
    pair.trap("history", "the-silent-week", key)
    pair.trap("other_product", "our-other-site", log)
    pair.trap("external_link", "thanks-to-strangers", "vyasa-cms")
    pair.trap("managed", "vyasa-assistant-setup", key)
    return "The site of an amateur choir: warm, teasing, never late.", pair
