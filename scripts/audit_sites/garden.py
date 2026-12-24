# SPDX-License-Identifier: Apache-2.0
"""The garden club: 60 pages and a draft, 13 defects. Plants, months, beds and the club's own pages."""
from audit_lib import Plan, a, ahead, always, button, callout, h, history, img, p, post, spread, table, ul

CONTEXT = "The website of a community garden: 34 shared plots, plain advice from members, friendly and short."
BEDS = {"long": ("long-bed", "the long bed"), "wall": ("south-wall", "the south wall"),
        "shade": ("shady-corner", "the shady corner"), "tunnel": ("the-tunnel", "the tunnel")}

# slug, name, bed, where and when to sow, depth, gap, when to pick, trouble, remedy, a remark of its own
PLANTS = [
    ("broad-beans", "Broad beans", "long", "outdoors in late October", "5 cm", "20 cm", "the pods feel full in June",
     "blackfly", "pinching out the tips", "Rosa swears by the old variety her father grew in Evora."),
    ("runner-beans", "Runner beans", "wall", "in pots in early May", "4 cm", "25 cm", "they are as long as a hand",
     "dry roots", "a trench of wet newspaper", "Last summer one row fed nine households and a school kitchen."),
    ("garlic", "Garlic", "long", "straight into the soil before Christmas", "3 cm", "15 cm",
     "half the leaves are yellow", "rust", "wider rows and less manure",
     "Plait it while the stems still bend, or they snap in your fingers."),
    ("onions", "Onions", "long", "as sets in the middle of March", "1 cm", "10 cm", "the necks fall over",
     "pigeons", "black thread on short sticks", "We store ours in old tights, one knot between two bulbs."),
    ("leeks", "Leeks", "long", "in a seed tray in February", "1 cm", "18 cm", "you need them, all winter",
     "leaf miner", "fine mesh from August", "Drop each seedling in a deep hole and let the water fill it."),
    ("carrots", "Carrots", "long", "in a drill from April on", "1 cm", "5 cm", "the shoulders show above the soil",
     "carrot fly", "a fence of fleece knee high", "Forked ones taste the same and make the children laugh."),
    ("parsnips", "Parsnips", "long", "in fresh seed at the end of March", "2 cm", "15 cm", "a hard frost has been",
     "canker", "sowing a few weeks later", "Germination takes a month, so mark the line with radishes."),
    ("beetroot", "Beetroot", "long", "in clusters from mid April", "2 cm", "10 cm", "they match a tennis ball",
     "sparrows", "netting for the first weeks", "Twist the tops off by hand, because a knife makes them bleed."),
    ("potatoes", "Potatoes", "long", "as chitted tubers around Easter", "12 cm", "35 cm", "the flowers have dropped",
     "blight", "cutting the tops at the first spots", "Plot nine once dug up forty kilos and a lost wedding ring."),
    ("peas", "Peas", "wall", "in a length of gutter in March", "3 cm", "5 cm", "the pods are round but still shiny",
     "mice", "starting them on a high shelf", "Hardly any reach the kitchen; most are eaten standing up."),
    ("tomatoes", "Tomatoes", "tunnel", "on a warm windowsill in early March", "1 cm", "45 cm",
     "they come off with a nudge", "split skins", "a little water every single day",
     "The yellow pear ones are Samir's, and free seed hangs in the shed."),
    ("cucumbers", "Cucumbers", "tunnel", "on their edge in late April", "2 cm", "50 cm", "they are still slim",
     "mildew", "air at both ends of the plastic", "Train them up a string and the fruit hangs straight."),
    ("peppers", "Peppers", "tunnel", "over a radiator in February", "1 cm", "40 cm", "they are green, or wait for red",
     "greenfly", "a thumb and some soapy water", "Our summers only just suffice, so choose an early kind."),
    ("aubergines", "Aubergines", "tunnel", "indoors as soon as January ends", "1 cm", "50 cm", "the skin still shines",
     "red spider mite", "a daily mist over the leaves", "Four fruits on a plant is plenty; remove the other flowers."),
    ("basil", "Basil", "tunnel", "in a shallow pan in May", "half a cm", "15 cm", "a stem has six leaves",
     "cold nights", "a second sheet of fleece", "Never put it in the fridge, where it goes black by morning."),
    ("chillies", "Chillies", "tunnel", "in a heated tray after New Year", "1 cm", "35 cm", "you dare",
     "dropped flowers", "shaking the plant at noon", "Label them twice: somebody once made a very loud soup."),
    ("melons", "Melons", "tunnel", "one to a pot in mid April", "2 cm", "90 cm", "the smell fills the plastic",
     "poor fruit set", "a soft brush from flower to flower", "Slip a tile below each one so that it stays dry."),
    ("rhubarb", "Rhubarb", "shade", "as a crown in November", "3 cm", "90 cm", "the second spring comes round",
     "crown rot", "keeping compost off the centre", "The leaves are poisonous; the stalks want an orange."),
    ("wild-garlic", "Wild garlic", "shade", "as bulbs in early autumn", "6 cm", "10 cm", "the leaves are young",
     "its habit of wandering", "a slate edge sunk in the ground",
     "Smell every leaf: lily of the valley looks alike."),
    ("mint", "Mint", "shade", "as a root cutting at any time", "4 cm", "30 cm", "the tea water boils",
     "its greed", "a bucket without a bottom", "There are five kinds along the path, and one smells of chocolate."),
    ("chard", "Chard", "shade", "thinly in late April", "2 cm", "25 cm", "outer leaves are a foot long",
     "bolting", "a drink in every dry week", "It stood through snow one winter and simply went on."),
    ("spinach", "Spinach", "shade", "a pinch each fortnight in spring", "2 cm", "8 cm", "leaves are as big as a spoon",
     "heat", "stopping in June and starting again later", "A whole carrier bag cooks down to one sad handful."),
    ("lettuce", "Lettuce", "shade", "on cool evenings from March", "half a cm", "20 cm", "the morning is still cool",
     "slugs", "copper tape round the frame", "Seed sleeps above 25 degrees, so shade the tray in July."),
    ("rocket", "Rocket", "shade", "every three weeks after the equinox", "1 cm", "5 cm", "it is a finger long",
     "flea beetle", "a cover of old curtain net", "Let one plant flower: the petals are peppery and pretty."),
    ("kale", "Kale", "long", "in a nursery row in May", "1 cm", "45 cm", "the bottom leaves are firm",
     "caterpillars", "a patient hunt twice a week", "Strip the rib out and rub salt in, says our cook Anneke."),
    ("sprouts", "Sprouts", "long", "under glass at the start of March", "2 cm", "70 cm", "the buttons are tight",
     "wind", "a stake and a firm boot", "Start at the bottom of the stalk and leave the crown for last."),
    ("cabbage", "Cabbage", "long", "in modules in April", "2 cm", "45 cm", "the heart resists your thumb",
     "club root", "lime in the winter before", "Cut a cross in the stump and four small heads follow."),
    ("courgettes", "Courgettes", "wall", "on a sunny sill in late April", "2 cm", "90 cm",
     "they are no longer than a pen", "a glut", "one plant for each family, no more",
     "Turn your back for a weekend and you own a marrow."),
    ("pumpkins", "Pumpkins", "wall", "in big pots in the first week of May", "3 cm", "150 cm",
     "the stalk turns to cork", "rotting undersides", "a bed of dry straw",
     "Scratch a name in the skin in August and it grows along."),
    ("sweetcorn", "Sweetcorn", "wall", "in cardboard tubes in late April", "3 cm", "35 cm", "the tassels go brown",
     "thin cobs", "planting a square and not a row", "Put the pan on first, then walk out to pick it."),
    ("strawberries", "Strawberries", "wall", "as runners in August", "1 cm", "40 cm", "the sun has warmed them",
     "blackbirds", "jam jars over the best trusses", "Replace the plants after three years, as they tire."),
    ("raspberries", "Raspberries", "wall", "as bare canes in December", "8 cm", "40 cm", "they slide off the core",
     "tangled canes", "two wires and some soft string", "Autumn kinds are cut to the ground, summer ones are not."),
    ("thyme", "Thyme", "wall", "on the surface of a tray in April", "1 mm", "25 cm", "the first flowers open",
     "wet feet", "a spade of grit in the hole", "Bees arrive before noon, so do your weeding afterwards."),
    ("asparagus", "Asparagus", "long", "as two year old crowns in March", "10 cm", "40 cm", "the third year begins",
     "a small grey beetle", "burning the old stems", "A good row outlives most friendships on the committee."),
]
ROLES = [
    ["{N} from our plots: {bed} suits this crop best.",
     "Most members try {n} in their first year, with plenty of room in {bed}.",
     "If you only have one free row in {bed}, we would fill it with {n}.",
     "You will find our {n} in {bed}, next to the blue label.",
     "Nobody needs green fingers for {n}. A spot in {bed} is enough."],
    ["Start {where}, {depth} deep, and leave {gap} between plants.",
     "Life begins {where}. Cover with {depth} of soil and thin out to {gap}.",
     "Our calendar says: {where}. The right depth is {depth}, the right distance {gap}.",
     "Begin {where}; a gap of {gap} looks wide at first, and {depth} of earth looks thin.",
     "We do it {where}. Measure {gap} with a stick, then push {depth} down."],
    ["The usual trouble is {trouble}. What helps is {remedy}.",
     "Watch for {trouble}: members fight it with {remedy}.",
     "When {trouble} spoils the fun, try {remedy} before anything from a bottle.",
     "Against {trouble} we know one cure that works, and that is {remedy}.",
     "Every year somebody asks about {trouble}. The answer is still {remedy}."],
    ["Pick when {pick}.",
     "Harvest time has come when {pick}, not sooner.",
     "Is it ready? Wait until {pick}.",
     "Bring a basket when {pick}.",
     "The moment to gather is when {pick}; a day late does no harm."],
    ["Good company in the next row: {next}.",
     "Read on about {next}, for the same soil.",
     "Once the row is empty, go on with {next}.",
     "Space left over? Then have a look at {next}.",
     "Members who grow this often have {next} too."],
]


def lower(name):
    return name[0].lower() + name[1:]


def plants():
    for i, (row, pick) in enumerate(zip(PLANTS, spread(len(PLANTS), 5))):
        slug, name, bed, where, depth, gap, when, trouble, remedy, remark = row
        after = PLANTS[(i + 1) % len(PLANTS)]
        fill = {"N": name, "n": lower(name), "bed": a(*BEDS[bed]), "where": where, "depth": depth, "gap": gap,
                "pick": when, "trouble": trouble, "remedy": remedy, "next": a(after[0], lower(after[1]))}
        intro, sow, care, harvest, onward = (ROLES[r][v].format(**fill) for r, v in enumerate(pick))
        # Not every page has the same build.
        middle = [h("Sowing"), p(sow), h("Trouble"), p(care)] if i % 3 else [h("How we grow it"), ul(sow, care)]
        yield post(slug, f"{name} on our plots", remark, f"2024-{i % 12 + 1:02}-{i % 27 + 1:02}",
                   p(intro), *middle, h("Harvest"), p(harvest), p(f"{remark} {onward}"),
                   updated=f"2026-0{i % 9 + 1}-11")


MONTH_PAGES = [
    ("january", "Order seed, clean pots and stay off wet ground. A boot in January is a puddle in May.", "chillies",
     "The only thing to sow now is a tray of"),
    ("february", "The snowdrops are out by the gate. Prune the apple trees on a dry morning and spread the first "
     "compost.", "peppers", "On the windowsill it is the turn of"),
    ("march", "Suddenly everything wants to be sown at once. Wait until the soil no longer sticks to your spade.",
     "asparagus", "Plant, with patience for three years,"),
    ("april", "Warm days fool us each year, and then a night of frost follows. Keep fleece within reach.", "beetroot",
     "Outdoors you can now trust"),
    ("may", "Swap seedlings at the shed on Saturday mornings. Harden off for a week before anything tender leaves the "
     "tunnel.", "runner-beans", "Put up the poles for"),
    ("june", "Hoe in the sun and the weeds die where they lie. The evenings are long enough for both plots and beer.",
     "peas", "Eat them straight from the plant:"),
    ("july", "Holidays begin, so agree who waters what. Write it on the board and not on a loose scrap of paper.",
     "courgettes", "Ask your neighbour to keep picking the"),
    ("august", "The store fills up. Dry herbs in the shed, boil jam at home and leave the windfalls for the hedgehog.",
     "strawberries", "Cut loose and replant the young"),
    ("september", "Mornings smell of mushrooms. Sow green manure on each bare patch before the light goes.",
     "pumpkins", "Leave them in the sun to harden, the"),
    ("october", "Rake leaves into the wire cage by the fence. In two years they are the best soil you ever had.",
     "broad-beans", "The first seed of next year goes in:"),
    ("november", "Drain the hoses, empty the butts and oil the shears. Whoever comes now gets soup from the big pan.",
     "rhubarb", "There is still time to divide the"),
    ("december", "Little grows, and that is fine. Walk round once a week to see whether the tunnel survived the wind.",
     "leeks", "For the soup you dig up some"),
]


def months():
    for i, (slug, text, plant, lead) in enumerate(MONTH_PAGES):
        name = next(r[1] for r in PLANTS if r[0] == plant)
        yield post(f"garden-in-{slug}", f"The garden in {slug.capitalize()}", text.split(". ")[0] + ".",
                   f"2023-{i + 1:02}-01", p(text), h("One job"), p(f"{lead} {a(plant, lower(name))}."))


def beds():
    return [
        post("long-bed", "The long bed", "Thirty metres of deep soil along the path, shared by twelve plots.",
             "2022-03-04",
             p("Thirty metres long and one spade deep when we began. After ten loads of manure it is two."),
             img("long-bed", "A long vegetable bed beside a gravel path", "The long bed, seen from the gravel path"),
             h("Who turns it"), p("We do not dig any more. Compost goes on top and the worms carry it down.")),
        post("south-wall", "The south wall", "Warm bricks, dry feet: the hottest place in the garden.", "2022-03-11",
             p("The bricks give their heat back until midnight, so climbers and lazy cats both like it here."),
             h("Water"), p(f"Rain never reaches the first half metre. See {a('how-we-water', 'how we water')}."),
             img("south-wall", "Fruit canes tied to wires on a brick wall", "The brick wall, with wires for the canes")),
        post("shady-corner", "The shady corner", "Under the lime tree hardly anything burns, and salad stays tender.",
             "2022-03-18", p("Three hours of sun is all you get below the lime tree. For leaves, that will do."),
             h("What fails"), p("Anything that should turn red. We tried, more than once, with great hope.")),
        post("the-tunnel", "The tunnel", "Eighteen metres of plastic, two doors and a rota for opening them.",
             "2022-03-25", p("Whoever comes first opens both doors. Whoever leaves last shuts them, also in July."),
             h("Places"), p("A strip costs five euros a year. Ask at the shed, because there is a list."),
             callout("Hot in there", p("Drink something before you start, and do not work alone at noon."))),
    ]


def articles():
    return [
        post("making-compost", "How we make compost", "Three bins, one fork and a year of patience.", "2023-06-02",
             p("Fill the left bin, turn the middle one, empty the right one. Nothing more is written on the sign."),
             h("What goes in"), table(["Yes", "No"], ["peel and tea leaves", "cooked food"],
                                      [a("cabbage", "cabbage stumps") + ", chopped", "roots of bindweed"],
                                      ["cardboard without tape", "cat litter"])),
        # Old and still true. Its link to the compost page goes through a redirect, and the external one is not ours.
        post("heavy-clay", "Gardening on heavy clay", "Our soil is clay. What that means for your back and your spade.",
             "2019-02-08", p("Clay holds water in a dry summer and holds your boot in a wet spring."),
             h("Three rules"), ul("Never step on the bed", "Cover bare soil before winter",
                                  f"Add {a('compost-heap', 'compost')} on top, each autumn"),
             p('Average frost dates are on <a href="https://weather.example.org/frost">the map of the weather '
               'service</a>.')),
        # Two posts on one subject, in different words.
        post("slugs-at-night", "Out with a torch: slugs at night", "A bucket, a torch and half an hour after dark.",
             "2024-05-17", p("They come out when you go to bed. So go later: an hour after sunset you can collect a "
                             f"hundred near the {a('lettuce', 'lettuce')}."),
             h("And then?"), p("Carry the bucket to the far side of the canal. They do walk back, but slowly.")),
        post("slug-traps", "Do beer traps work?", "Members tested beer, bran and copper against slugs for one summer.",
             "2025-09-12", p("Beer drew the most visitors, bran the fattest, and copper kept a pot clean for six weeks."),
             img("slug-trap", "A jar of beer sunk in the soil beside a lettuce",
                 "One of the jars with beer, sunk level with the soil, beside a lettuce"), h("Our verdict"),
             p(f"Traps help a little. {a('slugs-at-night', 'An evening walk with a torch')} helps more.")),
        post("how-we-water", "How we water", "Butts first, tap last: the rules for water in the garden.", "2023-04-20",
             p("Use the butts first. Water the soil and not the leaf, and do it before ten in the morning."),
             h("The tap"), p(ahead("2027-03-31", "The mains tap is shut off until 31 March 2027; bring a can.")),
             h("The butts"), p(history("The eight butts along the shed were a gift from the brewery in 2018.")),
             p(f"What to do with a full one in autumn is in {a('garden-in-november', 'the November jobs')}.")),
        post("open-day", "Visit us on the open day", "Cake, seedlings and a tour of the plots, once a year in June.",
             "2025-02-02", p(ahead("2027-06-12", "The next open day is on 12 June 2027, from ten until four.")),
             img("open-day", "Visitors at a table full of seedlings", "Visitors choosing from the table with seedlings"),
             h("For visitors"),
             p(f"Dogs stay outside. Children get a pot with {a('strawberries', 'a strawberry plant')}."),
             button("How to find us", "/about")),
    ]


def pages():
    return [
        post("about", "About the garden", "Who we are, where we are and how it began.", "2021-01-10",
             p(history("The garden opened on 3 May 2014, on the site of an old bus depot.")),
             p("There are 34 plots and a waiting list. The gate is in Canal Lane, behind the school."),
             h("Come and look"), p(f"You can walk in whenever the gate is open, or on {a('open-day', 'the open day')}."),
             type_="page"),
        # Only a menu links to it.
        post("join", "Join the garden", "What a plot costs and how long you wait for one.", "2021-01-10",
             p("A plot costs 40 euros a year and four mornings of shared work."), h("The list"),
             p(always("Plots are handed out once a year, on 1 March, in the order of the list.")), type_="page"),
        post("calendar", "Garden calendar", "What to do in each month of the year.", "2021-02-01",
             p("Twelve short lists, one for each month."),
             ul(*(a(f"garden-in-{m[0]}", m[0].capitalize()) for m in MONTH_PAGES)),
             h("Besides"), p(f"New here? Read about {a('heavy-clay', 'our heavy soil')} and "
                             f"{a('slug-traps', 'the great slug test')} first."), type_="page"),
    ]


def build():
    draft = post("seed-swap", "Seed swap: what to bring", "Paper bags, a pen and more seed than you need.", "2026-11-20",
                 p(f"Draft. Bring seed of your own, such as {a('thyme', 'thyme')}, with a name and a year."),
                 status="draft")
    plan = Plan({
        "today": "2026-11-30",
        "posts": [*pages(), *plants(), *months(), *beds(), *articles(), draft],
        "menus": [{"label": "Home", "path": "/"}, {"label": "About", "path": "/about"},
                  {"label": "Calendar", "path": "/calendar"}, {"label": "Join", "path": "/join"}],
        "redirects": [{"from": "/post/compost-heap", "to": "/post/making-compost"}],
        "contrast": [{"pair": "text on bg", "ratio": 12.6}, {"pair": "text on surface", "ratio": 11.1},
                     {"pair": "muted text on surface", "ratio": 5.2}, {"pair": "on_primary on primary", "ratio": 4.9}],
    })
    # A wrong address in a paragraph, in a button and in a table cell.
    plan.broken_link("garden-in-march", "paragraph", "/post/asparagus", "/post/asparagus-bed", "asparagus")
    plan.broken_link("open-day", "button", "/about", "/find-us", "about")
    plan.broken_link("making-compost", "table", "/post/cabbage", "/post/white-cabbage", "cabbage")
    # The draft still links to thyme, and readers cannot open a draft.
    plan.orphan("thyme", ("raspberries", "paragraph"))
    plan.orphan("slug-traps", ("calendar", "paragraph"))
    plan.stale("open-day", "The next open day is on 12 June 2027, from ten until four.",
               ahead("2026-06-13", "The next open day is on 13 June 2026, from ten until four."))
    plan.stale("how-we-water", "The mains tap is shut off until 31 March 2027; bring a can.",
               ahead("2026-03-31", "The mains tap is shut off until 31 March 2026; bring a can."))
    plan.missing_alt("slug-traps", "slug-trap", "jar|beer", "soil|lettuce")
    plan.missing_alt("south-wall", "south-wall", "wall", "wire|cane|brick")
    plan.skipped_heading("garden-in-may", "One job", 4)
    plan.vague_link("about", f"or on {a('open-day', 'the open day')}.",
                    f"or on the open day: read more {a('open-day', 'here')}.")
    plan.contrast("muted text on surface", 3.4)
    plan.duplicate("peas", "growing-peas", "Growing peas", "2026-03-08", ("south-wall", "paragraph", "climbers"),
                   ("3 cm", "4 cm"), ("Hardly any reach", "Very few reach"))
    return CONTEXT, plan
