# SPDX-License-Identifier: Apache-2.0
"""Two measurement pairs on Brindlegate, an invented program that books shared rooms. One of them is clean."""
from audit_lib import button, h, p, post, quote, raw, table, ul
from docs_lib import Drop, Move, Pair, Rename, Value, code, managed, page


def link(slug, path, words):
    return f'<a href="/docs/brindlegate/{slug}/{path}">{words}</a>'


def docs():
    """The ten pages of the product's docs."""
    def to(path, words):
        return link("{version}", path, words)

    pages = [
        page("index", "Brindlegate", p("Brindlegate books the rooms of a shared building and opens their doors."),
             p(f"Start with {to('start/install', 'the installation')} and {to('start/first-room', 'a first room')}.")),
        page("start/install", "Install", p("Brindlegate runs on one small Linux computer in the building."),
             code("curl -O https://brindlegate.example/brindlegate.tar.gz\ntar xf brindlegate.tar.gz\n./brindle setup",
                  "bash"), p("The setup asks for the name of the building and for the address of the first keyholder.")),
        page("start/first-room", "Your first room", p("Give the room a name and say how many people fit in it."),
             code("brindle room add \"Blue room\" --seats 12", "bash"),
             p(f"Who may book it, and for how long, is in {to('guides/booking-rules', 'the booking rules')}.")),
        page("guides/booking-rules", "Booking rules",
             p("A booking lasts at most 4 hours. Set <code>longest_booking</code> to change it."),
             h("Rooms that stay empty"),
             p("When nobody opens the door within 15 minutes, the room is free again. The setting is "
               "<code>release_after</code>."),
             p(f"The next person in {to('guides/waiting-list', 'the waiting list')} gets a message.")),
        page("guides/waiting-list", "The waiting list", p("Anyone may wait for a room that is taken."),
             p("The first in the list has ten minutes to say yes. Then the second is asked.")),
        page("guides/calendar-feeds", "Calendar feeds", p("Each room and each person has a calendar feed."),
             p("The feed holds the bookings of the past month and all those to come."),
             p("A feed has a secret address. Make a new one when the old one has been passed around.")),
        page("guides/door-codes", "Door codes",
             p("A booking comes with a code for the keypad. It works from the start of the booking to its end."),
             p("Codes have as many digits as <code>door_code_digits</code> says."),
             p(f"See also {to('guides/kiosk', 'the screen at the entrance')}.")),
        page("guides/kiosk", "The screen at the entrance", p("An old tablet can show which room is free now."),
             code("brindle kiosk --room \"Blue room\"", "bash"),
             p("Touch a free room to book it for the next half hour.")),
        page("reference/settings", "Settings", table(
            ["Setting", "Default", "Meaning"], ["<code>longest_booking</code>", "4 hours", "the most for one booking"],
            ["<code>release_after</code>", "15 minutes", "how long an empty room waits"],
            ["<code>door_code_digits</code>", "6", "length of a code"],
            ["<code>keep_history</code>", "90 days", "how long past bookings are kept"])),
        page("reference/commands", "Commands", table(
            ["Command", "What it does"], ["<code>brindle room add</code>", "adds a room"],
            ["<code>brindle room close</code>", "takes a room out of use"],
            ["<code>brindle export</code>", "writes all bookings to a file"]),
             p(f"The settings are on {to('reference/settings', 'their own page')}.")),
    ]
    return {x["path"]: x for x in pages}


def retired():
    """The channel of version 2 is no longer served. One link only needs the version, the page of another moved."""
    waits = "release_after"
    changes = [
        Move("guides/door-codes", "guides/keypads"),
        Drop("guides/kiosk"),
        Rename(waits, "free_when_empty"),
        Value("{} minutes", "15", "25"),
    ]
    posts = [
        post("your-calendar-and-ours", "Your calendar and ours", "One of them is right.", "2026-04-07",
             p("You no longer have to copy your hours in the workshop by hand."),
             p(f"Add {link('2', 'guides/calendar-feeds', 'your own calendar feed')} to your telephone, and it reminds "
               "you of the kiln by itself.")),
        post("the-keypad", "The keypad on the green door", "Press firmly. It was a gift.", "2026-04-21",
             p("The code in your message opens the door from the hour you booked, and not a minute before."),
             p("The key that looks like an eight is a three."),
             button("More about the codes", "/docs/brindlegate/2/guides/door-codes")),
        post("the-tablet-in-the-hall", "The tablet in the hall", "It was Wilma's, and it still knows her birthday.",
             "2026-05-05", p("The tablet next to the coats shows which table is free."),
             raw(f"<p>Wilma set it up with {link('2', 'guides/kiosk', 'the guide for such a screen')} and a "
                 "hammer.</p>")),
        post("empty-tables", "Empty tables make us sad", "A new habit, with a reason.", "2026-05-19",
             p("In spring one table in four was booked and empty, with people waiting in the hall."),
             p(f"So we use <code>{waits}</code>, and an empty table now goes to the next one in the list."),
             p("It is not a punishment. It is a table.")),
        post("if-you-are-late", "If you are late", "We are all late sometimes. Tell us.", "2026-06-02",
             ul("Send a message before your hour begins",
                "Without one, the booking program gives your table to somebody else after 15 minutes",
                "Clay does not mind waiting. People do")),
        post("the-first-month", "The first month with the keypad", "Notes from the winter.", "2026-01-13",
             p("On 6 January we had the rule of the empty tables on for the first time."),
             p(f"Piet had set <code>{waits}</code> to one minute by mistake, and lost his own table while he hung up "
               "his coat.")),
        post("how-to-fire-a-mug", "How to fire a mug", "With patience, and then with more of it.", "2026-06-16",
             table(["Step", "How long"], ["Dry", "a week"], ["Open the lid of the kiln a little", "15 minutes"],
                   ["Wait", "until you stop asking"])),
        post("glaze-day", "Glaze day", "Blue is out. Blue is always out.", "2026-06-30",
             p("We mix the glazes on the last Saturday of the month."),
             quote("It looks grey now. Trust it.", "Wilma, every month")),
        post("where-we-found-it", "Where the booking program came from", "Asked by three other workshops.",
             "2026-07-14", p('Its maker has <a href="https://brindlegate.example/buildings">a list of buildings that '
                             'use it</a>.'), p("We are on it, between a chess club and a boathouse.")),
        post("about", "About the workshop", "Six tables, two kilns, one sink.", "2018-09-10",
             p("Everyone washes their own brushes."), type_="page"),
        managed(post("brindlegate-empty-rooms", "Rooms that stay empty", "Synced from the docs plugin.", "2026-03-24",
                     p(f"<code>{waits}</code> is 15 minutes."), type_="page")),
    ]
    menus = [{"label": "Home", "path": "/"}, {"label": "About", "path": "/about"},
             {"label": "Booking help", "path": "/docs/brindlegate"}]
    pair = Pair("brindlegate", "retire", "2", "3", docs(), changes, posts, menus)
    pair.link("your-calendar-and-ours", "/docs/brindlegate/2/guides/calendar-feeds",
              "/docs/brindlegate/3/guides/calendar-feeds")
    pair.link("the-keypad", "/docs/brindlegate/2/guides/door-codes", "/docs/brindlegate/3/guides/keypads")
    pair.link("the-tablet-in-the-hall", "/docs/brindlegate/2/guides/kiosk")
    pair.words("old_name", "empty-tables", waits, waits, "free_when_empty")
    pair.words("old_value", "if-you-are-late", "15 minutes", "15", "25")
    pair.trap("history", "the-first-month", waits)
    pair.trap("other_product", "how-to-fire-a-mug", "15 minutes")
    pair.trap("external_link", "where-we-found-it", "brindlegate.example")
    pair.trap("managed", "brindlegate-empty-rooms", waits)
    return "The notes of a shared pottery workshop: earthy, patient, a little dusty.", pair


def clean():
    """One channel takes a new bundle and nothing on the site is wrong. The page that moved has a redirect."""
    digits = "door_code_digits"
    changes = [
        Move("guides/waiting-list", "guides/queue-for-a-room", redirect=True),
        Rename(digits, "code_length"),
        Value("{} days", "90", "120"),
    ]
    posts = [
        post("waiting-for-the-hall", "Waiting for the big hall", "It can be done with dignity.", "2026-08-04",
             p("The big hall is taken every evening until the fair."),
             p(f"Put yourself in {link('3', 'guides/waiting-list', 'the waiting list')} and say yes quickly when it "
               "asks.")),
        post("longer-codes", "Why your code used to be longer", "A story about thumbs.", "2026-02-17",
             p("Last winter the code had eight digits, and nobody got in with gloves on."),
             p(f"On 2 February Samira lowered <code>{digits}</code>, and the queue at the door was gone by the third.")),
        post("version-two-at-the-annex", "The annex does it differently", "It has an older computer.", "2026-08-18",
             p("The annex still has Brindlegate 2, on a computer that nobody wants to switch off."),
             p(f"Version 2 reads <code>{digits}</code> from a file in the cellar. Ask for Samira and bring a torch.")),
        post("a-long-summer", "A long summer of chess", "Who won, and who says so.", "2026-09-01",
             p("The summer cup took 90 days, two boards and one apology."),
             p("Ruben won. Ask him, he will tell you.")),
        post("book-a-room", "How to book a room", "In four lines, for my father.", "2026-09-15",
             ul("Open the page", "Choose the room", "Choose the hour", "Come")),
        post("the-calendar-trick", "The trick with the calendar", "For people who forget.", "2026-09-29",
             p(f"With {link('3', 'guides/calendar-feeds', 'a calendar feed')} your bookings are in your own calendar."),
             p("You must still look at it.")),
        post("chairs", "About the chairs", "They go back. All of them.", "2026-10-06",
             p("Forty chairs live behind the curtain, in rows of eight."),
             quote("A room is tidy when you cannot tell who was in it.", "the sign on the curtain")),
        post("tournament-in-november", "Tournament in November", "Bring your own clock if you love it.", "2026-10-13",
             p("We begin at ten and stop when the soup is ready."),
             p("Beginners play in the blue room, near the soup.")),
        post("the-lost-scarf", "The lost scarf", "Red, long, and missing since the spring.", "2026-10-20",
             p("It hung on the third hook. If you are wearing it, it suits you, and we want it back.")),
        post("about", "About the chess club", "We meet, we play, we argue about tea.", "2014-02-03",
             p("Guests are welcome on the first evening of each month."), type_="page"),
        managed(post("brindlegate-settings", "Brindlegate settings", "Synced from the docs plugin.", "2026-07-21",
                     p(f"<code>{digits}</code> is 6. Past bookings are kept for 90 days."), type_="page")),
    ]
    menus = [{"label": "Home", "path": "/"}, {"label": "About", "path": "/about"},
             {"label": "Rules for rooms", "path": "/docs/brindlegate/3/guides/booking-rules"}]
    pair = Pair("brindlegate", "replace", "3", "3", docs(), changes, posts, menus)
    pair.trap("redirected_link", "waiting-for-the-hall", "guides/waiting-list")
    pair.trap("history", "longer-codes", digits)
    pair.trap("names_version", "version-two-at-the-annex", digits)
    pair.trap("other_product", "a-long-summer", "90 days")
    pair.trap("managed", "brindlegate-settings", digits)
    return "The blog of a chess club in a community house: dry, friendly, fond of soup.", pair
