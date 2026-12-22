# SPDX-License-Identifier: Apache-2.0
"""Two tuning pairs on Larchkeep, an invented backup tool for small offices. One of them is clean."""
from audit_lib import button, h, p, post, quote, raw, table, ul
from docs_lib import Drop, Move, Pair, Rename, Reword, Value, code, managed, page

PROMISE = "A backup is finished only when Larchkeep has read it back and compared every file."


def link(slug, path, words):
    return f'<a href="/docs/larchkeep/{slug}/{path}">{words}</a>'


def docs():
    """The nine pages of the product's docs."""
    def to(path, words):
        return link("{version}", path, words)

    pages = [
        page("index", "Larchkeep", p("Larchkeep copies the files of a small office to a second place, every night."),
             p(f"New here? {to('start/install', 'Install it')}, then {to('start/first-backup', 'make a first backup')}.")),
        page("start/install", "Install", p("Larchkeep runs on Linux and on most network disks."),
             code("curl -O https://larchkeep.example/larchkeep.deb\nsudo apt install ./larchkeep.deb", "bash"),
             p("It needs 200 MB of disk and one free evening.")),
        page("start/first-backup", "Your first backup", p("Name a source and a vault, then start the run by hand."),
             code("larch vault create /mnt/second-disk\nlarch run --source /srv/office", "bash"), p(PROMISE),
             p(f"After that, {to('guides/schedule', 'put it on a schedule')}.")),
        page("guides/schedule", "Schedule", p("A run starts at 02:30 unless you set <code>night_start</code>."),
             code("night_start = \"02:30\"\npause_on_battery = true", "toml"),
             p("A run that is missed starts when the machine wakes up.")),
        page("guides/retention", "How long backups are kept",
             p("Larchkeep keeps 30 daily backups, then one for each month. Set <code>keep_daily</code> to change it."),
             h("What is never deleted"), p("The newest backup of a source stays, however old it is.")),
        page("guides/restore", "Restore files", p("Pick a day and a folder:"),
             code("larch restore --day 2026-03-01 --into /tmp/back /srv/office/letters", "bash"),
             p("A restore never writes over a file that is there. It puts the old one beside it.")),
        page("guides/tape", "Tape drives", p("Larchkeep can write a monthly copy to an LTO tape."),
             p("Label the tape by hand. The tool asks for it by that label.")),
        page("reference/settings", "Settings", table(
            ["Setting", "Default", "Meaning"], ["<code>night_start</code>", "02:30", "when the nightly run starts"],
            ["<code>keep_daily</code>", "30", "daily backups kept"],
            ["<code>bandwidth_cap</code>", "8 MB/s", "most that a run sends in a second"],
            ["<code>pause_on_battery</code>", "true", "waits while a laptop runs on its battery"])),
        page("reference/exit-codes", "Exit codes", table(
            ["Code", "Meaning"], ["0", "all files copied and compared"], ["3", "some files were open and left out"],
            ["7", "the vault is full"]),
             p(f"What to do about a full vault is in {to('guides/retention', 'the page on keeping backups')}.")),
    ]
    return {x["path"]: x for x in pages}


def retired():
    """The channel of version 4 is no longer served once version 5 is there."""
    changes = [
        Move("guides/retention", "guides/keeping-backups"),
        Drop("guides/tape"),
        Rename("bandwidth_cap", "upload_limit"),
        Value("{}", "30", "45"),
        Reword(PROMISE, "A backup counts as done once each file has been read back from the vault and found the same."),
    ]
    posts = [
        post("a-week-after-the-flood", "A week after the flood", "What was wet, and what was not.", "2026-02-16",
             p("The cellar stood under water to the third shelf. The second disk stood on the fourth floor."),
             p(f"We had {link('4', 'guides/restore', 'the files back')} before the carpet was dry.")),
        post("how-far-back", "How far back can we go?", "The answer, for everyone who asks on a Friday.", "2026-03-02",
             p("Somebody always needs the letter from before the last change but two."),
             p("We hold 30 daily copies. Older than that, there is one for each month."),
             button("Read how it works", "/docs/larchkeep/4/guides/retention")),
        post("slow-mornings", "Slow mornings on the line", "The backup was still talking when we came in.",
             "2026-03-16", p("On Mondays the run was not done at eight, and the telephone sounded like a duck."),
             p("Now <code>bandwidth_cap</code> is set to 3 MB/s, and the duck is gone.")),
        post("why-we-trust-it", "Why we trust this backup", "We have met the other kind.", "2026-03-30",
             p("Our first tool said that all was well for two years. It had copied an empty folder."),
             quote(PROMISE, "The Larchkeep docs"), p("We still try a restore on the first Monday of each month.")),
        post("tape-in-the-safe", "A tape in the safe", "Once a month, with gloves on.", "2026-04-13",
             p("Our notary likes things that she can lock away."),
             raw(f"<p>How the drive is set up: see {link('4', 'guides/tape', 'the page on tape drives')}.</p>")),
        post("thirty-years", "Thirty years of Wren and Daughters", "With cake, and the founder's hat.", "2026-05-04",
             p("The firm began with 30 clients and a typewriter that had no letter Q."),
             p("Two of those clients came to the party.")),
        post("before-the-move", "What we changed before the move", "Notes from the old office.", "2025-09-01",
             p("On 14 August 2025 we turned <code>bandwidth_cap</code> down, because the movers shared our line."),
             p("The movers never knew.")),
        post("the-new-scanner", "The new scanner", "It scans both sides and hums.", "2026-05-18",
             p("It sends its files to the office folder, and the nightly run takes them from there."),
             p("Please do not feed it the thick paper.")),
        post("holiday-cover", "Who looks after things in August", "Names, numbers and one key.", "2026-06-08",
             p("Bram has the key. Ilse has the number of the man with the pump.")),
        post("about", "About the firm", "Bookkeeping for people who make things.", "2021-03-01",
             p("We keep the books of forty workshops, and we keep them twice."), type_="page"),
        managed(post("larchkeep-settings", "Larchkeep settings", "Synced from the docs plugin.", "2026-01-12",
                     p("<code>bandwidth_cap</code> is 8 MB/s, and <code>keep_daily</code> is 30."), type_="page")),
    ]
    menus = [{"label": "Home", "path": "/"}, {"label": "About", "path": "/about"},
             {"label": "Backup docs", "path": "/docs/larchkeep"}]
    pair = Pair("larchkeep", "retire", "4", "5", docs(), changes, posts, menus)
    pair.link("a-week-after-the-flood", "/docs/larchkeep/4/guides/restore", "/docs/larchkeep/5/guides/restore")
    pair.link("how-far-back", "/docs/larchkeep/4/guides/retention", "/docs/larchkeep/5/guides/keeping-backups")
    pair.link("tape-in-the-safe", "/docs/larchkeep/4/guides/tape")
    pair.words("old_value", "how-far-back", "We hold 30", "30", "45")
    pair.words("old_name", "slow-mornings", "bandwidth_cap", "bandwidth_cap", "upload_limit")
    pair.words("old_quote", "why-we-trust-it", PROMISE, PROMISE, changes[-1].new)
    pair.trap("other_product", "thirty-years", "30 clients")
    pair.trap("history", "before-the-move", "bandwidth_cap")
    pair.trap("managed", "larchkeep-settings", "bandwidth_cap")
    return "The notes of a small bookkeeping firm: neat, kind and a little old-fashioned.", pair


def clean():
    """The docs changed and nothing on the site is wrong. Every place that looks wrong is a trap."""
    changes = [
        Move("guides/schedule", "guides/nightly-runs", redirect=True),
        Rename("pause_on_battery", "wait_on_battery"),
        Value("{}", "02:30", "01:15"),
    ]
    posts = [
        post("one-evening-setup", "Set it up in one evening", "With soup, and without a manual.", "2026-07-06",
             p("Two commands and a second disk. The soup took longer."),
             p(f"The night run is explained in {link('5', 'guides/schedule', 'the page on schedules')}.")),
        post("laptops-on-the-road", "Laptops on the road", "What happens to a backup on a train.", "2026-07-13",
             p("A laptop that sleeps makes no copies, and that is fine."),
             p("It catches up at home. Give it an evening on the cable.")),
        post("the-laptop-story", "The laptop that never slept", "A short story with a hot ending.", "2026-01-26",
             p("In January we had turned <code>pause_on_battery</code> off, and one bag got very warm."),
             p("The bag is fine. The sandwich was not.")),
        post("night-train", "The night train to the fair", "Pack light and bring your own pillow.", "2026-08-03",
             p("The train leaves at 02:30 from platform four, and the kiosk is closed."),
             p("Bring coffee. Bring more coffee than that.")),
        post("restore-day", "Restore day", "Four times a year we lose a file on purpose.", "2026-08-17",
             p(f"Everyone brings back one file with {link('5', 'guides/restore', 'the restore command')}."),
             p("The slowest one buys the buns.")),
        post("full-vault", "When the vault is full", "It happens to tidy people too.", "2026-08-31",
             p(f"Exit code 7 means a full vault. {link('5', 'reference/exit-codes', 'The other codes')} are milder.")),
        post("two-disks", "Why two disks are not too many", "One is none, says the electrician.", "2026-09-14",
             p("He has said it for years, and since the thunderstorm we listen.")),
        post("version-four", "How version 4 did it", "For the two machines that still have it.", "2026-03-09",
             p("Until version 4 the run started at 02:30, right when the cleaning robot came by."),
             p("They met twice.")),
        post("spare-parts", "The drawer of spare parts", "Screws, a fan and a thing nobody knows.", "2026-09-28",
             p("If you know what the thing is, write it on the label.")),
        post("about", "About the repair shop", "We mend what others throw away.", "2020-10-10",
             p("Three benches, one cat and a backup."), ul("Radios", "Lamps", "Most toasters"), type_="page"),
        managed(post("larchkeep-schedule", "Larchkeep schedule", "Synced from the docs plugin.", "2026-07-01",
                     p("The run starts at 02:30 and respects <code>pause_on_battery</code>."), type_="page")),
    ]
    menus = [{"label": "Home", "path": "/"}, {"label": "About", "path": "/about"},
             {"label": "Larchkeep", "path": "/docs/larchkeep/5"},
             {"label": "Schedules", "path": "/docs/larchkeep/5/guides/schedule"}]
    pair = Pair("larchkeep", "replace", "5", "5", docs(), changes, posts, menus)
    pair.trap("redirected_link", "one-evening-setup", "guides/schedule")
    pair.trap("history", "the-laptop-story", "pause_on_battery")
    pair.trap("other_product", "night-train", "02:30")
    pair.trap("names_version", "version-four", "02:30")
    pair.trap("managed", "larchkeep-schedule", "02:30")
    return "The blog of a repair shop for old appliances: short, warm, proud of its cat.", pair
