# SPDX-License-Identifier: Apache-2.0
"""Three measurement pairs on Mosskettle, an invented controller that waters greenhouses. One of them is clean."""
from audit_lib import h, p, post, quote, raw, table, ul
from docs_lib import Drop, Move, Pair, Remove, Rename, Reword, Value, code, managed, page

FAILSAFE = "When Mosskettle is not sure, it does not water."


def link(slug, path, words):
    return f'<a href="/docs/mosskettle/{slug}/{path}">{words}</a>'


def docs():
    """The ten pages of the product's docs."""
    def to(path, words):
        return link("{version}", path, words)

    pages = [
        page("index", "Mosskettle", p("Mosskettle opens and closes the valves of a greenhouse."),
             p(FAILSAFE), p(f"Begin with {to('start/install', 'the installation')}.")),
        page("start/install", "Install", p("Put the controller above the highest pipe and join it to your network."),
             code("sudo apt install ./mosskettle.deb\nmoss pair", "bash"),
             p(f"Then {to('start/first-bed', 'set up a first bed')}.")),
        page("start/first-bed", "Your first bed", p("A bed is one valve and at least one sensor."),
             code("moss bed add tomatoes --valve 1 --sensor 1\nmoss soak tomatoes", "bash"),
             p("The second command opens the valve once, so that you can look for leaks."),
             p("Add <code>--ignore-rain</code> to water while it rains.")),
        page("guides/schedules", "Schedules", p("A bed is watered when its soil is dry, at the next hour you allow."),
             code("[beds.tomatoes]\ndry_below = 35\nhours = [\"06:00\", \"20:00\"]", "toml"),
             p("<code>dry_below</code> is the moisture in percent under which a bed counts as dry.")),
        page("guides/sensors", "Sensors", p("Mosskettle reads each sensor every 10 minutes."),
             p("Clean the two pins in spring. A sensor with dirty pins says that the soil is wet.")),
        page("guides/frost", "Frost", p("With <code>frost_guard</code> on, the valves stay shut near freezing."),
             p("The pipes must be empty before the first night of frost. No setting does that for you.")),
        page("guides/tanks", "Water tanks", p("A float in the tank tells Mosskettle how much water is left."),
             p("Below 40 litres it waters only the beds that you marked as thirsty.")),
        page("guides/rain", "Rain", p("The rain gauge stands outside, away from the roof."),
             p("After 5 millimetres of rain the open beds are left out for a day.")),
        page("reference/settings", "Settings", table(
            ["Setting", "Default", "Meaning"], ["<code>dry_below</code>", "35", "moisture that counts as dry"],
            ["<code>frost_guard</code>", "true", "keeps the valves shut near freezing"],
            ["<code>longest_soak</code>", "20 minutes", "a valve never stays open longer"])),
        page("reference/commands", "Commands", table(
            ["Command", "What it does"], ["<code>moss pair</code>", "finds the controller"],
            ["<code>moss bed add</code>", "adds a bed"], ["<code>moss soak</code>", "waters one bed now"]),
             h("Options"), p("<code>moss soak</code> takes <code>--ignore-rain</code>.")),
    ]
    return {x["path"]: x for x in pages}


def added():
    """A version comes next to the old one: a setting and a command have other names, and an option is gone."""
    dry, soak, rain = "dry_below", "moss soak", "--ignore-rain"
    changes = [
        Rename(dry, "thirsty_under"),
        Rename(soak, "moss water"),
        Value("{} minutes", "20", "12"),
        Reword(FAILSAFE, "In doubt, Mosskettle keeps every valve shut."),
        Remove(rain, ((f"Add <code>{rain}</code> to water while it rains.", "It waits while it rains."),
                      (f"takes <code>{rain}</code>", "takes the name of one bed"))),
    ]
    posts = [
        post("what-dry-means", "What “dry” means", "Not the same for a fern and a cactus.", "2026-03-04",
             p("Every bed has its own number, and the number is on the stick in the soil."),
             p(f"For the ferns <code>{dry}</code> is 60. For the cactus it is a joke."),
             p("If you change a number, change the stick.")),
        post("water-by-hand", "Water by hand, from the office", "For the day that the sun surprises us.", "2026-03-18",
             ul("Look through the window first", f"Type <code>{soak} ferns</code> and press enter",
                "Walk over and look again")),
        post("what-if-it-sticks", "What if a sensor sticks?", "Then we have a pond. But a small one.", "2026-04-01",
             p("We had a pond once, in the old days, with a duck."),
             p("The controller shuts each valve after 20 minutes at the latest, whatever the sensor says.")),
        post("why-we-sleep-well", "Why we sleep well in July", "It is the sentence on the first page.", "2026-04-15",
             p("A machine with a tap makes people nervous. This calmed us:"), quote(FAILSAFE, "The Mosskettle docs"),
             p("We wish that our nephew worked like that.")),
        post("wet-leaves", "Wet leaves, dry roots", "When the outside beds need more than rain.", "2026-04-29",
             p("A short shower wets the leaves and not the roots."),
             p(f"Then start the bed by hand with <code>{rain}</code>, and it gets its water all the same.")),
        # Both places speak of the version that the school runs. It is still served.
        post("the-school-greenhouse", "The greenhouse at the school", "It has our old controller.", "2026-05-13",
             p(f"The children learn with Mosskettle 1.6, from "
               f"{link('1-6', 'start/first-bed', 'the first pages for 1.6')}."),
             p(f"In 1.6 the setting is called <code>{dry}</code>, and it is painted on their wall in green.")),
        post("the-cucumber-affair", "The cucumber affair", "It can be told now.", "2025-08-27",
             p("This summer the cucumbers tasted of nothing at all."),
             p(f"Lotte had set <code>{dry}</code> to 95 in June, and they had stood in soup until August.")),
        post("the-best-tomato-soup", "The best tomato soup", "From the ones that are too ugly to sell.", "2026-05-27",
             p("Cut them, salt them and leave them alone."),
             p("Cook them for 20 minutes with one onion. Do not add water. They have had enough.")),
        post("opening-hours-spring", "Open again from March", "The bell works. Ring it.", "2026-02-25",
             p("From Tuesday to Saturday, and on Sunday if you see a light.")),
        post("about", "About the nursery", "Ferns, tomatoes and advice.", "2012-04-16",
             p("The advice is free, and there is a lot of it."), type_="page"),
        managed(post("mosskettle-beds", "Setting up a bed", "Synced from the docs plugin.", "2026-02-18",
                     p(f"Set <code>{dry}</code> and try the bed with <code>{soak}</code>."), type_="page")),
    ]
    menus = [{"label": "Home", "path": "/"}, {"label": "About", "path": "/about"},
             {"label": "Our controller", "path": "/docs/mosskettle"}]
    pair = Pair("mosskettle", "add", "1-6", "1-7", docs(), changes, posts, menus)
    pair.words("old_name", "what-dry-means", dry, dry, "thirsty_under")
    pair.words("old_name", "water-by-hand", soak, soak, "moss water")
    pair.words("old_value", "what-if-it-sticks", "20 minutes", "20", "12")
    pair.words("old_quote", "why-we-sleep-well", FAILSAFE, FAILSAFE, changes[3].new)
    pair.words("removed_name", "wet-leaves", rain, rain)
    pair.trap("older_version_link", "the-school-greenhouse", "/docs/mosskettle/1-6/")
    pair.trap("names_version", "the-school-greenhouse", "In 1.6 the setting")
    pair.trap("history", "the-cucumber-affair", dry)
    pair.trap("other_product", "the-best-tomato-soup", "20 minutes")
    pair.trap("managed", "mosskettle-beds", dry)
    return "The blog of a plant nursery run by two sisters: dry, practical, quick to laugh.", pair


def replaced():
    """One channel takes a new bundle: a page moved, one is gone, and a name, a number and a sentence changed."""
    guard = "frost_guard"
    pins = "A sensor with dirty pins says that the soil is wet."
    changes = [
        Move("guides/frost", "guides/cold-nights"),
        Drop("guides/tanks"),
        Rename(guard, "shut_near_freezing"),
        Value("every {} minutes", "10", "4"),
        Reword(pins, "Dirt on the pins makes dry soil look wet."),
    ]
    posts = [
        post("the-first-cold-night", "The first cold night", "What we do before we go to bed.", "2026-10-07",
             p("The forecast says two degrees, and the forecast is an optimist."),
             raw(f"<p>Empty the pipes first. The rest is in {link('1-6', 'guides/frost', 'the page on frost')}.</p>")),
        post("rain-in-a-barrel", "Rain in a barrel", "Nine barrels, to be exact.", "2026-07-08",
             p("The roof gives us more water than the tap does, and it sends no bill."),
             p("Two people and a ladder put the float in the last barrel. The ladder has been returned.")),
        post("who-closes-the-valves", "Who closes the valves at night?", "Nobody has to get up.", "2026-10-21",
             p("New volunteers ask this in their first autumn."),
             p(f"Leave <code>{guard}</code> on and go home. The valves stay shut when it is cold."),
             p("The door you must close yourself.")),
        post("be-patient-with-the-screen", "Be patient with the screen", "It is not broken, it is calm.", "2026-07-22",
             table(["What you see", "How fresh it is"], ["Moisture of the beds", "read every 10 minutes"],
                   ["The weather", "look outside"], ["The note about the cake", "from March"])),
        post("spring-cleaning", "Spring cleaning for sensors", "With an old toothbrush. Not yours.", "2026-03-25",
             p("Pull them out, brush them, put them back in the same bed."), quote(pins, "The Mosskettle docs"),
             p("Bed four was thirsty for two weeks because of this, and it never complained.")),
        post("the-frozen-tap", "The frozen tap", "An old story, told every winter.", "2025-12-03",
             p("On the last night of November the tap by the gate froze and broke."),
             p(f"Somebody had turned <code>{guard}</code> off that afternoon to test it, and then there was cake.")),
        post("bus-to-the-garden", "The bus to the garden", "Line six, and then your feet.", "2026-06-10",
             p("On Saturdays there is a bus every 10 minutes, and on Sundays there is a bus."),
             p("Get off at the water tower.")),
        post("seed-swap", "Seed swap in February", "Bring what you have too much of.", "2026-02-04",
             p("Write the name on the bag. “Green, probably” is not a name.")),
        post("the-scarecrow", "The scarecrow has a new coat", "The birds have sent their regards.", "2026-06-24",
             p("The coat was the chairman's. The birds sit on it."),
             p("We call it a success, for the birds are no longer on the peas.")),
        post("about", "About the garden", "Thirty plots and one greenhouse.", "2019-03-11",
             p("There is a waiting list. It moves when somebody moves."), type_="page"),
        managed(post("mosskettle-frost", "Mosskettle and frost", "Synced from the docs plugin.", "2026-01-21",
                     p(f"<code>{guard}</code> is on unless you turn it off."), type_="page")),
    ]
    menus = [{"label": "Home", "path": "/"}, {"label": "About", "path": "/about"},
             {"label": "Watering", "path": "/docs/mosskettle/1-6/guides/schedules"},
             {"label": "The barrels", "path": "/docs/mosskettle/1-6/guides/tanks"}]
    pair = Pair("mosskettle", "replace", "1-6", "1-6", docs(), changes, posts, menus)
    pair.link("the-first-cold-night", "/docs/mosskettle/1-6/guides/frost", "/docs/mosskettle/1-6/guides/cold-nights")
    pair.menu("/docs/mosskettle/1-6/guides/tanks")
    pair.words("old_name", "who-closes-the-valves", guard, guard, "shut_near_freezing")
    pair.words("old_value", "be-patient-with-the-screen", "every 10 minutes", "10", "4")
    pair.words("old_quote", "spring-cleaning", pins, pins, changes[-1].new)
    pair.trap("history", "the-frozen-tap", guard)
    pair.trap("other_product", "bus-to-the-garden", "every 10 minutes")
    pair.trap("managed", "mosskettle-frost", guard)
    return "The site of a community garden: many hands, mild jokes, real dirt.", pair


def clean():
    """The old channel is retired and nothing on the site is wrong: its links into the docs name no version."""
    longest, soak = "longest_soak", "moss soak"
    changes = [
        Move("guides/rain", "guides/rain-and-snow"),
        Drop("guides/tanks"),
        Rename(longest, "valve_open_at_most"),
        Rename(soak, "moss water"),
        Value("After {} millimetres", "5", "8"),
    ]
    posts = [
        post("who-waters-the-orchids", "Who waters the orchids?", "Not you. Please, not you.", "2026-05-06",
             p("The orchids are watered by a machine, and the machine has never had a bad day."),
             p('How it thinks is written in <a href="/docs/mosskettle">its docs</a>.')),
        post("the-old-controller", "The old controller", "It hangs in the corridor, for the visitors.", "2026-05-20",
             p("Under the glass is the controller from our first year. It ran Mosskettle 1.6."),
             p(f"In 1.6 you typed <code>{soak}</code> to water a bed, and the card next to it says so.")),
        post("the-great-flood", "The great flood of the fern room", "Nobody drowned, and one shoe floated.",
             "2025-11-19", p("It was a Wednesday, and the drain was full of leaves."),
             p(f"We had raised <code>{longest}</code> for the palms that week, and the ferns got the same."),
             p("The shoe belongs to the director.")),
        post("small-trees-small-pots", "Small trees, small pots", "How to keep a tree for eighty years.", "2026-06-03",
             ul("Cut the roots every second spring", "Choose a pot that is 5 centimetres deep, not more",
                "Talk to it, if it helps you")),
        post("a-copy-for-the-library", "A copy for the library", "Printed, bound and slightly damp.", "2026-06-17",
             p('The makers keep <a href="https://mosskettle.example/manuals/1-6.pdf">the printed manual of 1.6</a> on '
               "their own site."), p("The library has the copy that fell in the pond.")),
        post("evening-tour", "The evening tour", "With torches, and moths.", "2026-07-01",
             p("We start when it is dark and stop when the moths are tired."),
             p("Wear something that is not white.")),
        post("a-flower-that-smells", "A flower that smells of fish", "Children love it.", "2026-07-15",
             p("It opens for two days, and the ticket office opens its window."),
             quote("I have smelled worse, but I was at sea.", "a visitor from the coast")),
        post("plant-names", "Why plants have two names", "One for the post, and one for love.", "2026-07-29",
             p("The Latin one is the same everywhere. The other one is the one your grandmother used.")),
        post("photographs", "May I take photographs?", "Yes. The plants hold still.", "2026-08-12",
             p("No flash in the moth room. The moths have asked us.")),
        post("about", "About the glasshouse", "Eight rooms, from desert to rain.", "2013-06-01",
             p("The café is in the ninth, where it is dry."), type_="page"),
        managed(post("mosskettle-commands", "Mosskettle commands", "Synced from the docs plugin.", "2026-04-22",
                     p(f"<code>{soak}</code> waters one bed, for as long as <code>{longest}</code> allows."),
                     type_="page")),
    ]
    menus = [{"label": "Home", "path": "/"}, {"label": "About", "path": "/about"},
             {"label": "How we water", "path": "/docs/mosskettle"}]
    pair = Pair("mosskettle", "retire", "1-6", "1-7", docs(), changes, posts, menus)
    pair.trap("names_version", "the-old-controller", soak)
    pair.trap("history", "the-great-flood", longest)
    pair.trap("other_product", "small-trees-small-pots", "5 centimetres")
    pair.trap("external_link", "a-copy-for-the-library", "mosskettle.example")
    pair.trap("managed", "mosskettle-commands", longest)
    return "The site of a public glasshouse: precise, welcoming, proud of its smells.", pair
