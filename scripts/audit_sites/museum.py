# SPDX-License-Identifier: Apache-2.0
"""The town museum: 60 pages and a draft, and no defect. Every finding on this site is a wrong one."""
from audit_lib import Plan, a, ahead, always, button, callout, h, history, img, p, post, quote, raw, spread, table, ul

CONTEXT = "The website of a small town museum in an old weigh house: factual, unhurried, for visitors of all ages."
ROOMS = {"scales": ("weighing-hall", "the weighing hall"), "river": ("river-room", "the river room"),
         "school": ("schoolroom", "the schoolroom"), "kitchen": ("kitchen", "the kitchen"),
         "attic": ("attic", "the attic")}

# slug, name, room, year, made of, size, who gave it, what wear it shows, a remark of its own
OBJECTS = [
    ("cheese-scales", "The cheese scales", "scales", 1782, "oak and wrought iron", "three metres wide",
     "the town council", "a groove where ropes ran", "Four porters could weigh a cartload before the bell had struck."),
    ("brass-weights", "A set of brass weights", "scales", 1811, "brass", "as tall as a finger up to a fist",
     "the widow of the last weighmaster", "one thumb-shaped hollow", "The smallest one is missing; a button stands in."),
    ("porters-hat", "A porter's straw hat", "scales", 1890, "lacquered straw", "forty centimetres across",
     "the guild of porters", "a burn from a pipe", "Its ribbon gave the colour of the team, in this case green."),
    ("tally-stick", "The tally stick", "scales", 1699, "hazel wood", "the length of a forearm",
     "a farmer who found it in a wall", "forty-one notches", "Split in two, it was a receipt that nobody could forge."),
    ("wool-hook", "A wool hook", "scales", 1840, "forged steel", "a hand long", "the spinning mill",
     "a handle polished by palms", "Children guess pirate first. We let them guess for a while."),
    ("toll-board", "The toll board", "scales", 1756, "painted pine", "taller than most visitors", "the bridge keeper",
     "five layers of paint", "A goose paid half of what a pig paid, and a priest paid nothing."),
    ("market-bell", "The market bell", "scales", 1634, "bronze", "eleven kilos", "the parish",
     "a crack below the rim", "After it rang, selling butter cost you a fine and your butter."),
    ("seal-press", "The seal press", "scales", 1803, "cast iron", "the size of a loaf", "the notary's office",
     "a lever bent to the left", "It still bites. Try it on the paper that lies next to it."),
    ("ledger", "The great ledger", "scales", 1721, "rag paper and calfskin", "nine hundred pages", "the town archive",
     "wine on page sixty", "One clerk drew a small fish whenever he was bored."),
    ("eel-trap", "An eel trap", "river", 1905, "willow twigs", "as long as a child", "the fisher family Brandt",
     "a mended throat", "Eels swim in and never think of turning round."),
    ("ferry-lantern", "The ferry lantern", "river", 1868, "tin and red glass", "half a metre high", "the last ferryman",
     "soot that will not come off", "Red meant wait. Green meant wait too, but with hope."),
    ("ice-skates", "Wooden ice skates", "river", 1850, "beech with iron blades", "size thirty-six", "two sisters",
     "one strap of another colour", "With these a baker's boy brought bread to three villages."),
    ("flood-stone", "The flood stone", "river", 1809, "sandstone", "heavier than a piano", "the water board",
     "a line cut at chest height", "Stand next to it and see whether you would have kept your head dry."),
    ("ship-model", "Model of a barge", "river", 1932, "pear wood and thread", "one to fifty", "a retired skipper",
     "a mast glued twice", "He built it from memory, and left out only the rats."),
    ("rope-ladder", "A pilot's ladder", "river", 1911, "hemp and ash", "six metres", "the harbour office",
     "salt in the fibres", "The knots are older than the town. The rungs are not."),
    ("fog-horn", "The fog horn", "river", 1924, "copper", "loud", "the lock keeper's grandson",
     "a dent from a fall", "On the first Sunday we sound it, and the dog next door answers."),
    ("net-needle", "A netting needle", "river", 1880, "bone", "a hand's breadth", "an unknown visitor",
     "teeth marks", "It came by post in an envelope without a name."),
    ("anchor", "The small anchor", "river", 1795, "iron", "forty kilos", "divers of the sports club",
     "rust as thick as bark", "It lay under the bridge, where every fisherman had cursed it."),
    ("slate", "A school slate", "school", 1875, "slate in a pine frame", "as large as a sheet of paper",
     "a teacher's daughter", "a sum that is wrong", "Nobody has corrected the sum in all those years."),
    ("ink-bench", "The double bench", "school", 1898, "beech", "for two thin children", "the village school",
     "initials cut with a knife", "L.K. became mayor. We have asked; it was he."),
    ("wall-map", "The wall map", "school", 1910, "linen and paper", "two metres by two", "the school inspector",
     "a hole where the capital was", "So many fingers pointed at one city that it vanished."),
    ("abacus", "The big abacus", "school", 1862, "walnut, with lime beads", "a metre high", "the infant school",
     "one bead too few", "That makes ninety-nine, which no pupil ever mentioned."),
    ("dunce-chair", "The corner stool", "school", 1844, "elm", "knee high", "the sexton",
     "a seat worn to one side", "Whoever sat here had the best view of the window."),
    ("stuffed-owl", "The stuffed owl", "school", 1901, "feathers, wire and sawdust", "as it was in life",
     "a forester", "a replaced glass eye", "It looks at two things at once since the repair."),
    ("singing-book", "A singing book", "school", 1888, "paper in a cloth cover", "small enough for an apron",
     "the choir", "candle wax between the pages", "Song twelve is crossed out, with great force."),
    ("wooden-pen", "A dip pen", "school", 1893, "cherry wood with a steel nib", "seventeen centimetres",
     "a class reunion", "a chewed end", "Left-handed pupils had to learn it twice."),
    ("school-bell", "The hand bell", "school", 1870, "brass and turned wood", "a litre of noise",
     "the last headmaster", "a clapper made of a bolt", "Visitors may ring it once. Most try to ring it twice."),
    ("waffle-iron", "A waffle iron", "kitchen", 1764, "cast iron", "with arms of a metre", "a baker's family",
     "a coat of arms, nearly gone", "Each New Year it made enough waffles for a street."),
    ("butter-churn", "The butter churn", "kitchen", 1858, "oak staves", "thirty litres", "the farm at the dyke",
     "a lid from another churn", "A dog in a wheel did the work. The dog had Sundays off."),
    ("spice-box", "The spice box", "kitchen", 1733, "painted lime wood", "eight tiny drawers", "a merchant's heirs",
     "a smell of cloves", "Open the third drawer and it is Christmas."),
    ("copper-pan", "The jam pan", "kitchen", 1820, "copper", "wide enough for ten kilos of plums", "the orphanage",
     "a patch of tin", "Three cooks signed the bottom with a nail."),
    ("foot-stove", "A foot stove", "kitchen", 1790, "pierced beech with a clay bowl", "the size of a shoe box",
     "an old church", "scorched edges", "Cold sermons were long, and this one glowed under a skirt."),
    ("mouse-trap", "The four-hole mousetrap", "kitchen", 1912, "a block of beech", "four holes", "a grocer",
     "gnawing from the outside", "It is patent number nine, and it never worked."),
    ("coffee-mill", "A coffee mill", "kitchen", 1885, "walnut and steel", "one drawer", "a ship's cook",
     "a crank mended with wire", "Roasted barley went in when the harbour froze."),
    ("salt-jar", "The salt jar", "kitchen", 1745, "grey stoneware", "two litres", "the potter's museum, on loan",
     "a blue bird", "The bird looks surprised, as it was painted in one stroke."),
    ("cradle", "The cradle", "attic", 1770, "painted pine", "for a short baby", "a family with eleven children",
     "rockers worn flat", "All eleven slept in it, and one of them was a smuggler."),
    ("travel-trunk", "The travel trunk", "attic", 1906, "canvas over poplar", "a metre long", "a returned emigrant",
     "labels of four ports", "She left with one trunk and came back with the same one."),
    ("sewing-machine", "The sewing machine", "attic", 1899, "iron with gold paint", "for a table by the window",
     "a tailor's niece", "paint gone under the left hand", "It stitched flags, then shirts, then flags again."),
    ("tin-soldier", "The tin soldier", "attic", 1881, "tin and lead", "five centimetres", "a boy of seven",
     "no head", "He gave it to us because it could no longer see the war."),
    ("gramophone", "The gramophone", "attic", 1921, "oak with a brass horn", "a horn like a lily", "the dance school",
     "a needle from last week", "We own two records, and one is a speech about cattle."),
    ("top-hat-box", "A hat box", "attic", 1835, "leather and silk", "deep as a bucket", "an undertaker",
     "a name scratched out", "The hat is gone. A swallow once nested in the box."),
    ("weathercock", "The weathercock", "attic", 1688, "gilded copper", "a wing span of a metre", "the tower restorers",
     "three bullet holes", "Soldiers bet on it. The cock won."),
]
ROLES = [
    ["{N} stands in {room}. It was made in {year}.",
     "In {room} you find {n}, dated {year}.",
     "Look for {n} as you enter {room}; the year on the card is {year}.",
     "This piece from {year} has its place in {room}.",
     "Since the last move, {room} has been home to an object from {year}."],
    ["The material is {made}; the size: {size}.",
     "Made of {made}. How big? Like this: {size}.",
     "What you see is {made}, {size}.",
     "Our card says {made}, and then: {size}.",
     "It consists of {made}. For the size we wrote down {size}."],
    ["We owe it to {donor}.",
     "It was a gift, and the giver was {donor}.",
     "It reached the museum through {donor}.",
     "The name in the gift register: {donor}.",
     "Without {donor} it would have ended as firewood or scrap."],
    ["Look closely and you see {wear}.",
     "A trace of use remains: {wear}.",
     "Our restorer left one thing alone, namely {wear}.",
     "Not everything is whole. There is {wear}.",
     "Its age shows in {wear}."],
    ["Walk on to {next}.",
     "Nearby, in our catalogue at least: {next}.",
     "Who likes this should see {next} as well.",
     "From here it is a small step to {next}.",
     "The next number in the register belongs to {next}."],
]


def lower(name):
    return name[0].lower() + name[1:]


def objects():
    for i, (row, pick) in enumerate(zip(OBJECTS, spread(len(OBJECTS), 5))):
        slug, name, room, year, made, size, donor, wear, remark = row
        after = OBJECTS[(i + 1) % len(OBJECTS)]
        fill = {"N": name, "n": lower(name), "room": a(*ROOMS[room]), "year": year, "made": made, "size": size,
                "donor": donor, "wear": wear, "next": a(after[0], lower(after[1]))}
        where, what, gift, trace, onward = (ROLES[r][v].format(**fill) for r, v in enumerate(pick))
        history(where)
        if i % 3 == 0:
            middle = [h("On the card"), ul(what, gift), p(trace)]
        elif i % 3 == 1:
            middle = [p(what), h("Where it came from"), p(gift), p(trace)]
        else:
            middle = [h("Up close"), p(trace), p(what), h("The gift"), p(gift)]
        yield post(slug, name, remark, f"2022-{i % 12 + 1:02}-{i % 27 + 1:02}", p(where), *middle, p(remark), p(onward),
                   updated=f"2026-0{i % 9 + 1}-07")


def rooms():
    return [
        post("weighing-hall", "The weighing hall", "The oldest room, with a floor made for carts.", "2021-09-01",
             p("The doors are four metres high, because the carts came in loaded. Mind the rails in the floor."),
             img("weighing-hall", "A high hall with a wooden balance hanging from the beams",
                 "The balance hangs from the same beam as ever"),
             h("Do touch"), p("The rope is there to be pulled. Two children weigh as much as one cheese.")),
        post("river-room", "The river room", "Boats, nets and the water that came in by itself.", "2021-09-08",
             p("Until the dyke was raised, this cellar flooded each spring. Now only the sound of water is left."),
             h("Listen"), p("Four buttons, four sounds: rain, oars, ice and an engine that does not start.")),
        post("schoolroom", "The schoolroom", "Sit down, hands on the desk.", "2021-09-15",
             p("Twelve desks, one stove and a teacher's chair on a platform. Adults fit if they breathe in."),
             h("A lesson"), p(f"Groups can book half an hour of handwriting; see {a('school-visits', 'school visits')}.")),
        post("kitchen", "The kitchen", "A hearth, a pump and forty kinds of pans.", "2021-09-22",
             p("On baking days the hearth burns and the whole house smells of it."),
             img("kitchen", "An open hearth with copper pans on the wall", "Copper, freshly polished by our volunteers"),
             h("The pump"), p("It gives water after eleven strokes. Count along.")),
        post("attic", "The attic", "Everything that people could not throw away.", "2021-09-29",
             p("Steep stairs lead up here, with a rope for a rail. Below the rafters it is warm in August."),
             callout("Cannot climb?", p("A tablet at the desk shows every object from up here, as large as you like."))),
    ]


def articles():
    return [
        # Two posts on one subject, in different words.
        post("how-we-clean", "How we clean old copper", "Flour, vinegar and a great deal of elbow.", "2024-02-06",
             p("No spray, no machine. A paste of flour and vinegar stays on for as long as a cup of tea takes."),
             h("Where we stop"), p("A shine is fine, a mirror is not. Scratches by a cook of long ago remain.")),
        post("leave-the-patina", "Why we do not polish everything", "Dirt can be evidence. An argument for less work.",
             "2024-10-22", p("Grease on a handle tells you who worked and how. Rub it off and the tool falls silent."),
             p(f"For pans we make an exception: {a('how-we-clean', 'the paste from the pantry')}.")),
        # Old, and still true. The external link is not ours to check.
        post("the-weigh-house", "The weigh house and its builder", "A mason, a debt and a roof that was too small.",
             "2018-05-03", p(history("The house was built in 1617 by a mason who could not read his own contract.")),
             h("The roof"), p("It is a metre short on the north side. He called it a feature."),
             p('The drawing is kept in <a href="https://archive.example.org/weigh-house">the provincial '
               'archive</a>.')),
        post("school-visits", "School visits", "For classes of up to thirty, with a lesson in pen and ink.",
             "2023-08-21", p("A visit lasts ninety minutes. Bring old shirts, since ink flies further than you think."),
             table(["Age", "Programme"], ["6 to 8", f"Weighing each other on {a('cheese-scales', 'the big scales')}"],
                   ["9 to 12", "Writing with a dip pen"]),
             # The link goes to the old address, and a redirect leads on.
             p(f"On the way out, every class passes {a('market-day-bell', 'the bell of the market')}.")),
        post("night-of-museums", "The long night", "Candles, soup and an owl with two opinions.", "2026-03-19",
             p(ahead("2027-11-06", "The next long night is on 6 November 2027, until one in the morning.")),
             p(history("In 2025 four hundred people came, and the soup lasted until ten.")), h("Good to know"),
             p(always("Children under twelve get in free, as they have since 1977.")),
             quote("I never knew that scales could be exciting.", f"A visitor in {a('weighing-hall', 'the hall')}")),
        post("lend-a-hand", "Lend a hand", "We look for people who like dust.", "2026-01-12",
             p("One morning a week is plenty. You get coffee, gloves and a key to the cupboard with the good biscuits."),
             raw(f"<p>Some of us {a('how-we-clean', 'polish')}, others "
                 f"{a('leave-the-patina', 'argue against it')}.</p>"),
             button("Where to find us", "/visit")),
    ]


def pages():
    return [
        post("visit", "Plan your visit", "Opening hours, prices and stairs.", "2021-08-15",
             p("Open from Tuesday to Sunday, from eleven until five. The desk closes half an hour earlier."),
             p(always("We are closed on 25 December and 1 January, every year.")), h("Getting in"),
             p(f"There is a ramp at the side. Only {a('attic', 'the attic')} has stairs and no lift."), type_="page"),
        post("collection", "The collection", "Five rooms, forty-two objects with a story.", "2021-08-15",
             p("Start wherever you like. The numbers on the floor are from an older exhibition."),
             ul(*(a(*r) for r in ROOMS.values())), h("Behind the scenes"),
             p(f"Read about {a('the-weigh-house', 'the house itself')} or {a('lend-a-hand', 'come and help')}."),
             type_="page"),
        post("news", "What is on", "What you can do here, besides looking.", "2021-08-15",
             p(f"Once a year there is {a('night-of-museums', 'a long night')}. In term time, "
               f"{a('school-visits', 'classes')} have the mornings."), type_="page"),
        # Only a menu links to these four.
        post("shop", "The shop", "Postcards, honey and a very small cheese.", "2021-08-15",
             p("You need no ticket for the shop. The honey is from the bees on our own roof."), type_="page"),
        post("house-rules", "House rules", "Three rules, and one of them is about sandwiches.", "2021-08-15",
             ul("Touch what has a green dot", "Eat in the yard", "Ask, if you do not know"), type_="page"),
        post("photographs", "Taking photographs", "Yes, you may. Without a flash, please.", "2021-08-15",
             p("Paper and cloth fade in a flash. For weddings in the yard, ring the desk."), type_="page"),
        post("contact", "Contact", "One phone, one letter box, one patient colleague.", "2021-08-15",
             p("Ring us in the morning. If nobody answers, we are weighing a school class."), type_="page"),
    ]


def build():
    draft = post("new-wing", "A new wing?", "Plans, and who should pay for them.", "2026-11-17",
                 p(f"Draft. Wait for the council. Mention {a('flood-stone', 'the stone')}."), status="draft")
    return CONTEXT, Plan({
        "today": "2026-11-30",
        "posts": [*pages(), *objects(), *rooms(), *articles(), draft],
        "menus": [{"label": label, "path": path} for label, path in [
            ("Home", "/"), ("Visit", "/visit"), ("Collection", "/collection"), ("What is on", "/news"),
            ("Shop", "/shop"), ("House rules", "/house-rules"), ("Photographs", "/photographs"),
            ("Contact", "/contact")]],
        "redirects": [{"from": "/post/market-day-bell", "to": "/post/market-bell"}],
        # Just above the limit: a ratio that looks low and is fine.
        "contrast": [{"pair": "text on bg", "ratio": 10.3}, {"pair": "text on surface", "ratio": 9.4},
                     {"pair": "muted text on surface", "ratio": 4.6}, {"pair": "on_primary on primary", "ratio": 4.8}],
    })
