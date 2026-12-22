# SPDX-License-Identifier: Apache-2.0
"""The help centre of a small household app: 200 pages and a draft, 13 defects. Tasks, settings, messages, words,
questions, connections, devices and release notes."""
from audit_lib import Plan, a, ahead, always, button, callout, h, history, img, p, post, quote, raw, spread, table, ul

CONTEXT = "The help centre of Mopsy, an app for the lists, chores and costs of one household. Short, calm, no jargon."

# slug, title, where you begin, what you do, what happens then, the setting that goes with it, a remark of its own
LIST_TASKS = [
    ("share-a-list", "Share a list", "the Lists tab", "hold the list and pick a person",
     "they can tick things off within seconds", "who-can-edit", "Sharing one list does not open the others."),
    ("sort-by-shop", "Sort a list by shop", "the top of any list", "tap the small basket and drag the shops",
     "milk and bread stand together again", "shop-order", "Mopsy remembers a different order for each shop."),
    ("repeat-an-item", "Put an item on repeat", "the item itself", "swipe left and choose how often",
     "coffee returns by itself every second week", "week-start", "Handy for cat food, less so for birthday cake."),
    ("photo-on-item", "Add a photo to an item", "the pencil beside the item", "take a picture of the packet",
     "nobody brings home the wrong yoghurt", "photo-quality", "One photo for each item is the limit."),
    ("archive-a-list", "Put a finished list away", "the three dots of the list", "choose Archive",
     "it leaves your screen and stays searchable", "auto-archive", "The Christmas list is worth keeping."),
    ("bring-back-list", "Bring an archived list back", "the search field", "type a word from the list and open it",
     "a tap on Restore puts it on top", "auto-archive", "Ticks come back too, so clear them first."),
    ("make-a-chore", "Make a chore", "the Chores tab", "tap the plus and write what must be done",
     "the chore waits for a name", "chore-reminder", "Write it as an order: empty the bin, water the fern."),
    ("rotate-chores", "Take turns with a chore", "an existing chore", "switch on Take turns and put the names in order",
     "the next person is asked on Monday", "week-start", "Guests can be left out of the round."),
    ("swap-a-turn", "Swap a turn", "the chore with your name", "press Swap and choose somebody",
     "that person gets a question and may refuse", "chore-reminder", "A refusal is shown without a reason."),
    ("pause-chores", "Pause the chores for a holiday", "the calendar button", "mark the days you are away",
     "your turns move behind those of the others", "holiday-mode", "The plants do not know that you are away."),
    ("split-a-list", "Split a long list in two", "the list in edit mode", "select the items and press Move",
     "a second list opens with those items", "shop-order", "Good for two people in one supermarket."),
    ("print-a-list", "Print a list", "a computer", "open the list and use the print command of the browser",
     "a page with empty boxes comes out", "text-size", "Grandparents and fridge doors like paper."),
    ("voice-input", "Speak instead of typing", "the keyboard", "hold the microphone and name one thing after another",
     "each pause starts a new item", "language", "Say the amount first: two lemons."),
    ("scan-a-barcode", "Scan a barcode", "the plus button", "point the camera at the stripes",
     "name and size fill themselves in", "camera-access", "Loose vegetables have no stripes, so type those."),
    ("undo-a-tick", "Undo a tick", "the bottom of the list", "open Done and tap the item again",
     "it jumps back to its old place", "shake-to-undo", "Everybody ticks off the wrong cheese at some point."),
    ("add-a-note", "Leave a note for the household", "the Home tab", "write in the yellow field",
     "the note stays up until someone removes it", "notes-on-lock", "Three lines fit. A fourth one is cut off."),
    ("assign-an-item", "Ask one person for one item", "the item", "hold it and tap a face",
     "only that person gets a message", "quiet-hours", "Asking twice does not make it go faster."),
    ("set-a-deadline", "Give a chore a deadline", "the clock on the chore", "choose a day and, if you like, an hour",
     "the chore turns orange on the last day", "chore-reminder", "Orange is the worst it gets. Nothing turns red."),
    ("copy-a-list", "Copy a list for next time", "the three dots of the list", "choose Copy and give it a name",
     "you have the same items without ticks", "who-can-edit", "Camping trips get easier every year this way."),
    ("group-items", "Put items in groups", "a list with more than ten items", "press Group and accept the proposal",
     "headings such as Fruit and Frozen appear", "shop-order", "Wrong group? Drag the item, and it stays there."),
    ("add-a-child", "Add a child without a phone", "the Household page", "choose Person without a phone",
     "the child gets a colour and can have chores", "child-view", "A parent ticks off the chore for them."),
    ("leave-household", "Leave a household", "your own name", "scroll down and press Leave",
     "your chores go back to nobody", "account-lock", "Settle the costs first, because you lose sight of them."),
    ("find-an-item", "Find out who bought it", "the search field", "type the product and open the history",
     "you see a name and a day", "history-length", "This is for gifts and allergies, not for quarrels."),
    ("use-offline", "Use a list without a signal", "the cellar of any supermarket", "just go on ticking",
     "everything is sent as soon as you are outside", "sync-mobile", "Two people may buy the same butter meanwhile."),
    ("change-colours", "Give each person a colour", "the Household page", "tap the round picture and pick a shade",
     "chores and costs take on that colour", "dark-mode", "Patterns are there for those who mix up red and green."),
]
LIST_ROLES = [
    ["Start at {where}.", "Open {where} first.", "Everything begins at {where}.", "Go to {where}.",
     "You will find this at {where}."],
    ["There you {do}.", "Now {do}.", "What to do: {do}.", "Then simply {do}.", "The trick is to {do}."],
    ["After that, {then}.", "The result: {then}.", "If all went well, {then}.", "A moment later {then}.",
     "You are done when {then}."],
    ["It works together with {setting}.", "Not what you expected? Look at {setting}.",
     "You can tune this under {setting}.", "The matching switch is {setting}.", "See also {setting}."],
]

# slug, title, when you need it, the first step, the second step, what to watch, the word behind it
COST_TASKS = [
    ("add-a-cost", "Write down a cost", "someone pays for the whole house", "Tap the coin and type the amount",
     "Pick who paid; the rest is divided by heads", "Cents that cannot be divided go to the payer.", "share"),
    ("uneven-split", "Divide a cost unevenly", "one person eats meat and the other does not",
     "Open the cost and press Parts", "Move the sliders until it feels fair",
     "The parts always add up to a hundred.", "share"),
    ("settle-up", "Settle up", "the month is over", "Press Settle on the Costs tab",
     "Pay each other outside the app and confirm it", "Mopsy never moves money itself.", "balance"),
    ("monthly-rent", "Enter the rent once", "the same amount returns each month", "Make a cost and choose Repeat",
     "Set the day on which it leaves your bank", "A rise in rent only changes the months that follow.", "standing-cost"),
    ("photo-of-receipt", "Keep a receipt", "you may have to bring something back", "Photograph it on a dark table",
     "Cut off the edges with the two handles", "Thermal paper fades, the photo does not.", "receipt"),
    ("fix-a-cost", "Correct a wrong amount", "a comma went missing", "Open the cost and tap the number",
     "Type the right one and save", "The old amount stays visible in grey.", "audit-line"),
    ("household-pot", "Work with a shared pot", "you all put in money beforehand", "Make a pot and name it",
     "Book what everyone puts in, then pay from it", "A pot cannot go below zero.", "pot"),
    ("guest-cost", "Bill a guest", "a friend stays for a week", "Add the guest with an end day",
     "Mark the costs that they share", "After the last day the guest disappears from the list.", "guest"),
    ("other-currency", "Enter a cost in another currency", "you shop across the border", "Tap the sign before the amount",
     "Choose the currency; the rate of that day is used", "Your card may use another rate.", "day-rate"),
    ("budget", "Set a budget", "groceries eat up the holiday money", "Open a category and press Budget",
     "Enter an amount for a month", "You get one warning at four fifths, and no more.", "category"),
    ("export-costs", "Export the costs", "the tax office or your partner wants to see them",
     "Open the year on a computer", "Press Export and choose a spreadsheet",
     "Photos of receipts come as a separate file.", "category"),
    ("pay-back-part", "Pay back a part", "the whole sum is too much at once", "Press Settle and change the amount",
     "Confirm, and the rest stays open", "No interest is added, ever.", "balance"),
    ("deposit", "Keep track of a deposit", "somebody paid for the keys", "Enter it as a cost of the kind Deposit",
     "Link it to the person who gets it back", "It does not count in the monthly total.", "deposit-word"),
    ("cost-comment", "Discuss a cost", "you wonder what that lamp was for", "Open the cost and tap the balloon",
     "Ask your question; only the household reads it", "Comments cannot be changed after an hour.", "audit-line"),
    ("remove-a-cost", "Remove a cost", "it was entered twice", "Swipe the second one to the left",
     "Say why in two words", "The balance jumps back at once.", "bin"),
    ("who-owes-whom", "Read who owes whom", "five people share a house", "Open Costs and turn the phone sideways",
     "Follow the arrows from the payer", "Mopsy looks for the smallest number of payments.", "simplify"),
    ("energy-bill", "Divide the energy bill", "the yearly bill covers more than one tenant",
     "Enter the bill with its first and last day", "Mopsy counts the days that each person lived there",
     "Check the moving days of everyone before you save.", "day-share"),
]
COST_ROLES = [
    ["Use this when {when}.", "This helps if {when}.", "The moment for it: {when}.", "Say {when}. Then read on.",
     "Made for the times when {when}."],
    ["{one}. {two}.", "First step: {one}. Second step: {two}.", "{one}, and you are halfway. {two}.",
     "Begin like this. {one}. {two}.", "{one}. Next: {two}."],
    ["Behind it is the idea of {word}.", "The word to know is {word}.", "We explain the term under {word}.",
     "If a word is new to you, read {word}.", "More about the meaning at {word}."],
]

# slug, name, where it is, how it is set when you start, what it changes, the word or task behind it, a remark
SETTINGS = [
    ("who-can-edit", "Who may change a list", "Household, Rights", "everybody", "who can add and remove items",
     "member", "Ticking off is allowed for all, whatever you choose."),
    ("shop-order", "Order of the shops", "Lists, Shops", "by alphabet", "which shelf comes first on your screen",
     "sort-by-shop", "Walk through the shop once and drag as you go."),
    ("week-start", "First day of the week", "General, Calendar", "Monday", "when turns change and weeks are counted",
     "turn", "A change counts from the next week on."),
    ("photo-quality", "Quality of photos", "General, Storage", "medium", "how sharp photos are and how much room they take",
     "receipt", "Choose high if you keep receipts with small print."),
    ("auto-archive", "Archive by itself", "Lists, Tidy up", "after thirty days", "when a finished list goes away",
     "archive", "Never is also a choice, and a long screen the price."),
    ("chore-reminder", "Reminder for chores", "Chores, Messages", "at six in the evening", "the hour of the daily nudge",
     "nudge", "No chores for today means no message."),
    ("holiday-mode", "Holiday mode", "Your name, Away", "off", "whether you get turns and messages",
     "pause-chores", "It ends by itself on the day that you gave."),
    ("text-size", "Size of the text", "General, Screen", "the size of your phone", "letters in lists and on paper",
     "print-a-list", "The largest size shows six items on a small phone."),
    ("language", "Language", "General, Language", "the language of your phone", "menus, voice input and dates",
     "voice-input", "Each person in a house can have their own."),
    ("camera-access", "Use of the camera", "Your phone, Apps, Mopsy", "ask each time", "whether scanning and photos work",
     "scan-a-barcode", "The app looks only while the round button is on the screen."),
    ("shake-to-undo", "Shake to undo", "General, Gestures", "on", "what happens when the phone is shaken",
     "undo-a-tick", "Runners and parents of toddlers tend to switch it off."),
    ("notes-on-lock", "Notes on the locked screen", "Household, Notes", "hidden", "whether a visitor can read your notes",
     "add-a-note", "Think of door codes before you turn this on."),
    ("quiet-hours", "Quiet hours", "Your name, Messages", "from ten at night until seven",
     "when the phone stays silent", "nudge", "Messages wait and arrive together at breakfast."),
    ("child-view", "View for children", "Household, People", "off", "pictures in place of words",
     "add-a-child", "Costs are not shown in this view at all."),
    ("account-lock", "Lock with a fingerprint", "Your name, Safety", "off", "whether the app asks who you are",
     "passkey", "The lock is for this phone only."),
    ("history-length", "How long history is kept", "Household, History", "one year", "how far back you can search",
     "audit-line", "A shorter time removes the older lines for good."),
    ("sync-mobile", "Send over the mobile network", "General, Network", "on", "whether lists travel without wifi",
     "sync", "A month of lists is smaller than one song."),
    ("dark-mode", "Dark screen", "General, Screen", "like your phone", "the colour behind the words",
     "change-colours", "Kind to anyone who still reads in bed."),
    ("currency", "Currency of the house", "Costs, Money", "that of your country", "the sign in front of each amount",
     "other-currency", "Older costs keep the sign that they had."),
    ("rounding", "Rounding", "Costs, Money", "to the cent", "how small the parts of a cost can be",
     "share", "Whole numbers make settling by hand pleasant."),
    ("settle-day", "Day to settle", "Costs, Calendar", "the last day of the month", "when Mopsy proposes to settle up",
     "settle-up", "Pick the day after the wages arrive."),
    ("weekly-mail", "Weekly mail", "Your name, Messages", "off", "a summary in your mailbox on Sunday",
     "digest", "It holds no amounts, since mail can be read by others."),
    ("backup", "Copy on your own disk", "General, Storage", "never", "how often a file with everything is made",
     "export-costs", "Put it somewhere other than on the same phone."),
    ("analytics", "Help us with numbers", "General, Privacy", "off", "whether we may count which buttons are used",
     "telemetry", "We ask once and never again."),
    ("sounds", "Sounds", "General, Screen", "on", "the soft click when you tick something off",
     "undo-a-tick", "The click was recorded with a wooden spoon."),
]
SETTING_ROLES = [
    ["Where: {place}.", "The path is {place}.", "It lives under {place}.", "To get there: {place}.",
     "Look in {place}."],
    ["When you begin, it is set to: {default}.", "Out of the box: {default}.", "We chose {default} for new houses.",
     "Standard value: {default}.", "Leave it alone and it stays {default}."],
    ["It decides {effect}.", "With this you control {effect}.", "What it touches: {effect}.",
     "This setting is about {effect}.", "Change it to change {effect}."],
    ["Related: {link}.", "It matters most for {link}.", "Read {link} as well.", "People often come here from {link}.",
     "For the background there is {link}."],
]

# slug, the words on the screen, what is behind it, what to do, the page that helps, a remark of its own
ERRORS = [
    ("e11-no-signal", "E11: Nobody hears me", "the phone has no connection", "walk to a window or wait",
     "use-offline", "Your ticks are safe in the meantime."),
    ("e12-slow", "E12: This takes long", "the network is there but crawls", "close the video in the other room",
     "sync-mobile", "After a minute the app tries again without asking."),
    ("e13-full", "E13: No room left", "the phone has no free storage", "delete a few films",
     "photo-quality", "Mopsy itself is smaller than one of them."),
    ("e14-old-app", "E14: Please update me", "this version is more than a year old", "open the shop for apps",
     "supported-versions", "Your data waits on the other side."),
    ("e15-clock", "E15: What time is it?", "the clock of the phone is wrong by more than a day", "set it to automatic",
     "week-start", "Travellers see this after a long flight."),
    ("e21-wrong-code", "E21: That code is not mine", "a letter in the invitation was mistyped",
     "ask for a new code and paste it", "invitation", "There is no letter O in our codes, only zeros."),
    ("e22-code-old", "E22: This invitation has gone stale", "codes work for three days", "let the sender make another",
     "invitation", "A new code makes the old one useless."),
    ("e23-full-house", "E23: The house is full", "a household has room for twelve", "remove people who moved out",
     "member", "Are you a club? Write to us, we may have an idea."),
    ("e24-twice", "E24: You already live here", "the same mail address is in this household",
     "sign out and choose the other account", "leave-household", "Two phones with one account are fine."),
    ("e25-no-owner", "E25: Nobody has the key", "the last owner has left", "let the oldest member press Take over",
     "owner", "It takes two days, so that the owner can object."),
    ("e31-no-rights", "E31: You may look, not touch", "an owner limited who can change this list",
     "ask them, kindly", "who-can-edit", "The name of the owner is under the title."),
    ("e32-gone", "E32: It was here a minute ago", "somebody else deleted the item you opened", "look in the bin",
     "bin", "For thirty days nothing is truly gone."),
    ("e33-both", "E33: Two of you at once", "two people changed the same line", "choose the version you want to keep",
     "conflict", "This is rare, and mostly about the word cheese."),
    ("e34-long", "E34: That is a whole novel", "a list holds at most five hundred items", "split it",
     "split-a-list", "The record stands at four hundred and twelve."),
    ("e41-camera", "E41: I cannot see", "the camera is blocked or dirty", "wipe the glass, then look at the rights",
     "camera-access", "Flour on the lens is a classic."),
    ("e42-barcode", "E42: Never seen this one", "the product is not in our list", "type the name once",
     "scan-a-barcode", "From then on your household knows it."),
    ("e43-microphone", "E43: I did not catch that", "it was too loud around you", "hold the phone closer and try again",
     "voice-input", "A running tap is worse than a choir."),
    ("e51-amount", "E51: That is a lot of money", "an amount above ten thousand was entered", "check the comma",
     "fix-a-cost", "If it is right, press Yes, it is a roof."),
    ("e52-parts", "E52: The parts do not fit", "the pieces add up to less than the whole", "move one slider",
     "uneven-split", "The missing bit is shown in orange."),
    ("e53-rate", "E53: No rate for that day", "banks were shut on the day of your cost", "use the rate of the day before",
     "other-currency", "Happens at Easter, to people on holiday."),
    ("e54-pot-empty", "E54: The pot is empty", "you paid more than there was in it", "add money first",
     "household-pot", "Or book the last part as a normal cost."),
    ("e61-locked", "E61: Who are you?", "five wrong fingers in a row", "use the code of your phone",
     "account-lock", "Cold or wet hands are the usual suspects."),
    ("e62-signed-out", "E62: You were away for long", "you did not open the app for half a year", "sign in again",
     "passkey", "Everything is where you left it."),
    ("e71-calendar", "E71: The calendar says no", "your calendar ended the link", "connect it once more",
     "connect-calendar", "This follows a new password in nine cases out of ten."),
    ("e99-us", "E99: This one is on us", "something broke on our side", "do nothing and have a cup of tea",
     "status-page", "We get a message before you do."),
]
ERROR_ROLES = [
    ["The cause: {why}.", "You see this because {why}.", "What happened is that {why}.", "In plain words, {why}.",
     "It means that {why}."],
    ["To solve it, {cure}.", "The cure: {cure}.", "Please {cure}.", "Best you can do: {cure}.", "Try this: {cure}."],
    ["The page {link} tells more.", "Does it return? Then read {link}.", "Next stop: {link}.",
     "The long story is in {link}.", "We wrote about it under {link}."],
]

# slug, word, what it means, an example, a task that uses it
WORDS = [
    ("member", "Member", "Someone who lives in the household and has a say in it.",
     "Anna, Bo and their aunt upstairs are three of them.", "share-a-list"),
    ("owner", "Owner", "The person who can invite and remove people.",
     "Whoever made the household starts as one, and can hand it over.", "leave-household"),
    ("guest", "Guest", "A person who joins for some days and then vanishes by herself.",
     "Your cousin on the sofa bed, until Sunday.", "guest-cost"),
    ("turn", "Turn", "One round of a chore for one person.", "If three people do the dishes, yours returns every third day.",
     "rotate-chores"),
    ("nudge", "Nudge", "A message that reminds without a sound.", "The little orange dot at dinner time.",
     "set-a-deadline"),
    ("archive", "Archive", "The place for lists that are finished and not forgotten.",
     "Last summer's camping list sleeps there.", "archive-a-list"),
    ("bin", "Bin", "Where deleted things lie for thirty days.", "You can fish out a list, but not after the bin men came.",
     "remove-a-cost"),
    ("share", "Share", "The part of a cost that is yours.", "Four people, a pizza of twelve euros: three euros each.",
     "uneven-split"),
    ("balance", "Balance", "What you paid for others minus what they paid for you.",
     "Plus eight means that the house owes you eight euros.", "settle-up"),
    ("standing-cost", "Standing cost", "A cost that enters itself on a fixed day.", "Rent, internet, the piano teacher.",
     "monthly-rent"),
    ("receipt", "Receipt", "The photo that belongs to a cost.", "Without one a cost is fine too. It is only a habit.",
     "photo-of-receipt"),
    ("audit-line", "History line", "A grey line that says who changed what.",
     "Bo made 12.50 out of 125.00, on a Tuesday, at lunch.", "find-an-item"),
    ("pot", "Pot", "Money that all of you put in before it is spent.", "Twenty each for the weekend on the island.",
     "household-pot"),
    ("day-rate", "Day rate", "The exchange rate of the day on which you paid.",
     "Skis in March keep the rate of March, also in June.", "other-currency"),
    ("category", "Category", "A drawer for costs of one kind.", "Groceries, pets, plants, things that broke.", "budget"),
    ("deposit-word", "Deposit", "Money that somebody gets back one day.", "The keys of the shed, forty euros.", "deposit"),
    ("simplify", "Fewest payments", "The way in which we shorten a chain of debts.",
     "A owes B, B owes C: then A pays C and B is out of it.", "who-owes-whom"),
    ("day-share", "Share by days", "A part that depends on how long you lived there.",
     "In the house for half a year? Half of a yearly part.", "energy-bill"),
    ("passkey", "Passkey", "A key inside your phone that takes the place of a password.",
     "Your face or finger opens it, and there is nothing to remember.", "leave-household"),
    ("sync", "Sync", "The moment when two phones compare notes.", "You tick off the eggs, and the eggs turn grey at home.",
     "use-offline"),
    ("digest", "Digest", "One mail with a week inside.", "Seven chores done, two open, one swapped.", "swap-a-turn"),
    ("telemetry", "Usage numbers", "Counts of taps, without names.",
     "We learned from it that hardly anybody found the printer.", "print-a-list"),
    ("invitation", "Invitation", "A code of eight signs that opens the door of a household.",
     "Send it by message, or read it out across the table.", "add-a-child"),
    ("conflict", "Conflict", "Two changes to one line before the phones could talk.",
     "You wrote brown bread, he wrote white bread, both in the cellar.", "use-offline"),
]
WORD_ROLES = [
    ["For example: {example}", "Picture this. {example}", "In practice? {example}", "An example from a real house. {example}",
     "{example}"],
    ["You meet the word when you {task}.", "It turns up as soon as you {task}.", "Needed in order to {task}.",
     "It is easiest to grasp if you {task}.", "This plays a part when you {task}."],
]

# slug, question, the short answer, the longer one, the page to go on with
QUESTIONS = [
    ("is-it-free", "Is Mopsy free?", "Yes, for a household of up to four.",
     "From the fifth person on, the house pays two euros a month. Not each of you: the house.", "prices"),
    ("who-sees-my-lists", "Who can see my lists?", "Only people you invited.",
     "We cannot open them either. The key is on your phones, and our computers store a pile of scrambled letters.",
     "share-a-list"),
    ("lost-phone", "I lost my phone. What now?", "Sign out everywhere, from any other phone.",
     "Borrow one, sign in, and press the red button under your name. The lost phone forgets all within a minute.",
     "account-lock"),
    ("two-households", "Can I be in two households?", "Yes, in as many as five.",
     "Swipe over the name at the top to change houses. Costs never mix, not even when the people are the same.", "member"),
    ("no-smartphone", "My father has no smartphone", "Let him use the website or paper.",
     "The website works on an old computer. For the shopping he may like a printed sheet more.", "print-a-list"),
    ("moving-out", "We are splitting up", "Export first, then one of you leaves.",
     "We are sorry to hear it. Both of you can keep a file with the costs, and neither can delete that of the other.",
     "export-costs"),
    ("why-no-bank", "Why can I not pay inside the app?", "Because we do not want to be a bank.",
     "Banks need licences, and they need to know who you are. We would rather know as little as we can.", "settle-up"),
    ("pets", "Can the dog have chores?", "Add him as a person without a phone.",
     "Many houses do. He gets the turn for barking at the post, and someone else ticks it off.", "add-a-child"),
    ("delete-all", "How do I delete everything?", "With Delete household, at the very bottom.",
     "Only an owner sees the button. After thirty days no copy is left with us, not even a scrambled one.", "owner"),
    ("too-many-messages", "I get too many messages", "Keep the nudge and switch off the rest.",
     "Most people are happy with one at dinner time. Chats about lamps and cheese can wait until you look.",
     "quiet-hours"),
    ("wrong-price", "Why is a barcode price missing?", "We store names and no prices.",
     "A price differs from shop to shop and from week to week. Being wrong half of the time helps nobody.",
     "scan-a-barcode"),
    ("who-did-it", "Somebody ticks off chores they did not do", "Talk to each other. We cannot fix that.",
     "The history shows who pressed the box. Whether the bath is clean can only be seen in the bathroom.",
     "history-length"),
    ("old-tablet", "Will it run on our old tablet?", "If it can still show web pages, yes.",
     "Hang it in the kitchen and open the website. The app itself wants a system from the last six years.",
     "device-tablet"),
    ("student-house", "Does it suit a student house?", "Very well, up to twelve people.",
     "Make a pot for toilet paper and oil. Give each room its own shelf list. Let the dishes rotate by day.",
     "household-pot"),
    ("where-are-servers", "Where is our data?", "In two buildings, both in Finland.",
     "One is the spare for the other. They run on wind and water and heat a swimming pool nearby.", "analytics"),
    ("invite-by-link", "Why are invitations so short-lived?", "So that an old message is of no use to a stranger.",
     "Phones are sold, chats are forwarded. Three days is enough for anyone at your own table.", "invitation"),
    ("share-recipe", "Can I save recipes?", "Not as such, but a list can do the job.",
     "Call it Pancakes, put in flour, eggs and milk, and copy it each time the children ask.", "copy-a-list"),
    ("sort-wrong", "Yeast ended up under Frozen", "Drag it once and it will stay.",
     "Our groups come from a table made by three people in a kitchen in March. They had never baked.", "group-items"),
    ("landlord", "May the landlord join?", "As a guest, for one bill.",
     "He sees the costs that you mark for him and nothing more. Your chocolate stays your secret.", "guest-cost"),
    ("turn-unfair", "It is always my turn for the bins", "Look at the order of the names.",
     "Someone who joins is put behind you. After a holiday you get one extra round, and then it is even again.",
     "rotate-chores"),
    ("app-name", "Why is it called Mopsy?", "After a cat.",
     "She lay on the paper shopping list until nobody could read it. That is how the app was born.", "about"),
    ("send-idea", "I have an idea for the app", "Lovely. Send it to us in one sentence.",
     "We read all of them and build about one in forty. The grey bin for chores came from a boy of nine.", "contact"),
]
QUESTION_ROLES = [
    ["Go on with {link}.", "Also useful: {link}.", "If you want to know more, there is {link}.",
     "The details are on {link}.", "Then have a look at {link}."],
]

# slug, what you connect, what it gives you, how, the limit, a page that helps
CONNECTIONS = [
    ("connect-calendar", "Your calendar", "chores show up between your meetings", "copy the secret address into the calendar",
     "It is one way: a chore moved in the calendar stays put in Mopsy.", "e71-calendar"),
    ("connect-speaker", "A talking speaker", "you can shout eggs from the stove", "say connect Mopsy and read out four digits",
     "It hears everybody, so also the visitor who wants champagne.", "voice-input"),
    ("connect-watch", "Your watch", "the list is on your wrist while you push the cart", "open the watch app and tick our name",
     "Photos are left out because the screen is too small.", "photo-on-item"),
    ("connect-fridge", "A fridge with a screen", "everyone sees the list when they grab the milk",
     "scan the square on its door", "The fridge does not know what is inside it, whatever the shop said.", "member"),
    ("connect-doorbell", "The doorbell", "a parcel makes a chore for whoever is at home",
     "choose Parcel under the settings of the bell", "It needs somebody who marked themselves as present.", "make-a-chore"),
    ("connect-bank-file", "A file from your bank", "costs of the past month are proposed to you",
     "download the statement and drop it on the website", "We read it inside your browser, and it is not sent to us.",
     "add-a-cost"),
    ("connect-school", "The school calendar", "gym bags and free days stand among the chores",
     "paste the address that the school mailed you", "Some schools change that address every summer.", "connect-calendar"),
    ("connect-bins", "The waste calendar", "the right bin is named on the right evening", "enter your postcode and house number",
     "It covers about half of the towns. Ask yours to join.", "chore-reminder"),
    ("connect-plants", "Sensors for plants", "a dry fern asks for water by itself", "hold the sensor against the phone",
     "Each sensor counts as one chore at a time.", "nudge"),
    ("connect-meter", "The energy meter", "the bill can be divided before it arrives", "allow Mopsy in the portal of your grid",
     "The numbers come one day late.", "energy-bill"),
    ("connect-mail", "Your mailbox", "you can forward a receipt and find it under Costs",
     "save our secret mail address as a contact", "Files above ten megabytes are dropped without a word.",
     "photo-of-receipt"),
    ("connect-printer", "A label printer", "jars get a name and a day", "put both on the same wifi and press Find",
     "Only printers with a roll are found, not those with sheets.", "print-a-list"),
    ("connect-light", "A lamp", "the hall turns orange when a chore is late", "pick a lamp and a colour",
     "Not for bedrooms. We tried it.", "set-a-deadline"),
    ("connect-scale", "A kitchen scale", "flour goes on the list when the jar gets light",
     "weigh the empty jar first", "One scale can guard one jar.", "repeat-an-item"),
    ("connect-own-script", "Your own script", "you can do things that we never thought of", "make a key on the website",
     "Sixty calls a minute, then you wait for the next minute.", "connect-calendar"),
]
CONNECTION_ROLES = [
    ["Once connected, {gain}.", "What you get: {gain}.", "The nice part is that {gain}.", "From then on {gain}.",
     "Why bother? Because {gain}."],
    ["To connect, {how}.", "All you need to do is {how}.", "Setting it up is short: {how}.", "Steps: {how}.",
     "Do this once: {how}."],
    ["Stuck? Try {link}.", "It fits well with {link}.", "Before you start, read {link}.", "Most questions end at {link}.",
     "Related help: {link}."],
]

# slug, device, what it needs, what is special there, what is missing, a page that fits
DEVICES = [
    ("device-iphone", "On an iPhone", "Any model that still gets updates will do.",
     "Press the icon long and the last list opens.", "There is no pattern for the home screen yet.", "text-size"),
    ("device-android", "On an Android phone", "You need two gigabytes of memory and a camera.",
     "Put a list on the home screen as a small window.", "Very old phones cannot show the dark colours.", "dark-mode"),
    ("device-tablet", "On a tablet", "Stand it up in the kitchen and keep it plugged in.",
     "Two lists fit side by side, for two cooks.", "A tablet without a camera cannot scan.", "scan-a-barcode"),
    ("device-website", "In a browser", "Every browser of the last three years is fine.",
     "The keys N and Enter make typing a long list quick.", "Without a connection the website only reads.", "backup"),
    ("device-shared", "On a phone you share", "Make one account and call it Kitchen.",
     "Everyone chooses a face before they tick.", "Private notes cannot be used there.", "child-view"),
    ("device-reader", "With a screen reader", "All buttons have names, and lists say how long they are.",
     "A double tap with two fingers ticks off the item you just heard.", "The diagram of debts is read out as a table.",
     "who-owes-whom"),
    ("device-keyboard", "With a keyboard only", "Tab moves on, the arrows move inside a list.",
     "The question mark shows all keys.", "Dragging has a twin: press M and then up or down.", "sort-by-shop"),
    ("device-work", "On a phone from work", "Some employers block new apps, so ask first.",
     "Notes can be kept off the locked screen.", "Connections to your calendar may be forbidden.", "notes-on-lock"),
]

# version, day, what is new, what was mended, a page about it
NOTES = [
    ("5-9", "12 November 2026", "Guests now leave by themselves at midnight.", "The bin no longer counts itself.", "guest"),
    ("5-8", "8 October 2026", "Energy bills can be divided by days.", "A cost of zero stopped making noises.", "energy-bill"),
    ("5-7", "3 September 2026", "School calendars, just in time.", "Sunday was Monday for people in Samoa.",
     "connect-school"),
    ("5-6", "2 July 2026", "Holiday mode has an end day.", "Photos stand upright again.", "holiday-mode"),
    ("5-5", "28 May 2026", "Passkeys have replaced passwords.", "The letter ß no longer breaks a search.", "passkey"),
    ("5-4", "16 April 2026", "Scan a barcode in the dark, with the lamp on.", "Two ticks at once count as one.",
     "scan-a-barcode"),
    ("5-3", "5 March 2026", "Patterns for people who see few colours.", "The plus button hid behind the keyboard.",
     "change-colours"),
    ("5-2", "29 January 2026", "Budgets warn at four fifths.", "Rent on day 31 arrives in February as well.", "budget"),
    ("5-1", "4 December 2025", "Groups such as Fruit and Frozen.", "Yeast is no fish.", "group-items"),
    ("5-0", "6 November 2025", "A new look with bigger buttons.", "About ninety small things, and one large one.",
     "text-size"),
    ("4-9", "18 September 2025", "Chores can ask for a swap.", "A refused swap does not come back daily.", "swap-a-turn"),
    ("4-8", "10 July 2025", "The pot, for holidays and parties.", "Pots without a name got one.", "household-pot"),
    ("4-7", "22 May 2025", "Speak a whole list in one breath.", "It knows the difference between leek and leak.",
     "voice-input"),
    ("4-6", "3 April 2025", "Quiet hours for each person.", "Summer time made nobody late this year.", "quiet-hours"),
    ("4-5", "13 February 2025", "Print with boxes to tick.", "The last item fell off the paper.", "print-a-list"),
    ("4-4", "9 January 2025", "The sensor for plants.", "A cactus can be told to keep quiet.", "connect-plants"),
    ("4-3", "14 November 2024", "Deposits have a place of their own.", "Totals ignore them, as they should.", "deposit"),
    ("4-2", "26 September 2024", "Search looks through the archive.", "Accents do not matter in a search.",
     "bring-back-list"),
    ("4-1", "15 August 2024", "One mail a week, if you want it.", "The mail arrives once, not eleven times.", "weekly-mail"),
    ("4-0", "20 June 2024", "Costs, at last.", "Nothing, since all of it was new.", "add-a-cost"),
]

ALL = [*LIST_TASKS, *COST_TASKS, *SETTINGS, *ERRORS, *WORDS, *QUESTIONS, *CONNECTIONS, *DEVICES]
NAMES = {r[0]: r[1] for r in ALL}
NAMES.update({"prices": "the price list", "contact": "our contact page", "about": "the story of Mopsy",
              "status-page": "Is it down?", "supported-versions": "Which versions we support"})
PAGES = ("prices", "contact", "about")


def link(slug, said=None):
    said = said or NAMES[slug]
    return f'<a href="/{slug}">{said}</a>' if slug in PAGES else a(slug, said)


def low(text):
    return text[0].lower() + text[1:]


def fill(roles, pick, **facts):
    return [roles[r][v].format(**facts) for r, v in enumerate(pick)]


def day_of(year, i):
    return f"{year}-{i % 12 + 1:02}-{i % 27 + 1:02}"


def tasks():
    for i, (row, pick) in enumerate(zip(LIST_TASKS, spread(len(LIST_TASKS), 4))):
        slug, title, where, do, then, setting, remark = row
        begin, act, end, tune = fill(LIST_ROLES, pick, where=where, do=do, then=then, setting=link(setting))
        steps = [ul(begin, act)] if i % 2 else [p(begin), p(act)]
        yield post(slug, title, remark, day_of(2024, i), *steps, p(end), h("Good to know"), p(f"{remark} {tune}"))
    for i, (row, pick) in enumerate(zip(COST_TASKS, spread(len(COST_TASKS), 3))):
        slug, title, when, one, two, watch, word = row
        need, act, term = fill(COST_ROLES, pick, when=when, one=one, two=two, word=link(word))
        yield post(slug, title, f"For when {when}.", day_of(2024, i + 5), p(need), h("How"), p(act),
                   h("Watch out" if i % 2 else "One more thing"), p(f"{watch} {term}"))


def settings():
    for i, (row, pick) in enumerate(zip(SETTINGS, spread(len(SETTINGS), 4))):
        slug, title, place, default, effect, to, remark = row
        where, start, does, more = fill(SETTING_ROLES, pick, place=place, default=default, effect=effect, link=link(to))
        yield post(slug, title, f"About {effect}.", day_of(2023, i), p(does), ul(where, start), p(f"{remark} {more}"))


def errors():
    for i, (row, pick) in enumerate(zip(ERRORS, spread(len(ERRORS), 3))):
        slug, title, why, cure, to, remark = row
        cause, solve, more = fill(ERROR_ROLES, pick, why=why, cure=cure, link=link(to))
        yield post(slug, title, remark, day_of(2025, i), p(cause), h("What you can do"), p(solve), p(f"{remark} {more}"))


def meanings():
    for i, (row, pick) in enumerate(zip(WORDS, spread(len(WORDS), 2))):
        slug, word, meaning, example, task = row
        shown, used = fill(WORD_ROLES, pick, example=example, task=link(task, low(NAMES[task])))
        yield post(slug, word, meaning, day_of(2023, i + 3), p(meaning), p(shown), p(used))


def questions():
    for i, (slug, title, short, long, to) in enumerate(QUESTIONS):
        more = QUESTION_ROLES[0][i % 5].format(link=link(to))
        yield post(slug, title, short, day_of(2025, i + 4), p(f"<strong>{short}</strong>"), p(long), p(more))


def connections():
    for i, (row, pick) in enumerate(zip(CONNECTIONS, spread(len(CONNECTIONS), 3))):
        slug, title, gain, how, limit, to = row
        good, act, more = fill(CONNECTION_ROLES, pick, gain=gain, how=how, link=link(to))
        yield post(slug, title, f"So that {gain}.", day_of(2025, i + 7), p(good), h("Connect"), p(act),
                   h("Limits"), p(limit), p(more))


def devices():
    for i, (slug, title, needs, special, missing, to) in enumerate(DEVICES):
        yield post(slug, title, special, day_of(2024, i + 2), p(needs), h("Special here"), p(special),
                   h("Not there"), p(f"{missing} See {link(to)}."))


def iso(day):
    number, month, year = day.split()
    months = "January February March April May June July August September October November December".split()
    return f"{year}-{months.index(month) + 1:02}-{int(number):02}"


def note_title(version):
    return f"Version {version.replace('-', '.')}"


def notes():
    said = ["Out on {day}.", "{day}: in all shops for apps.", "We sent this one out on {day}."]
    for i, (version, day, new, mended, to) in enumerate(NOTES):
        yield post(f"version-{version}", note_title(version), new, iso(day), p(history(said[i % 3].format(day=day))),
                   h("New"), p(f"{new} The page to read is {low(link(to))}."), h("Mended"), p(mended))


def articles():
    return [
        post("status-page", "Is it down?", "How to see whether it is us or your wifi.", "2025-02-11",
             p('Look at <a href="https://status.mopsy.example/">our status board</a>. It runs in another building, so it '
               "also works when we do not."),
             img("status-board", "The status board with four green lights and one orange light",
                 "The board on a bad day: four green lights and an orange one for photos"),
             h("All green, and still nothing?"), p(f"Then start with {link('e11-no-signal', 'the message E11')}.")),
        post("supported-versions", "Which versions we support", "The version of the app, and until when it works.",
             "2026-09-01", p("We keep the last three large versions alive."),
             table(["Version", "What you get", "Read more"],
                   ["5", "everything", link("5-0-note", "the new look")], ["4", "repairs only", "ask for an update"],
                   ["3", "nothing", link("e14-old-app", "the message E14")]),
             h("The end of version 4"),
             p(ahead("2027-06-30", "Version 4 gets its last repairs on 30 June 2027."))),
        post("first-evening", "Your first evening with Mopsy", "From an empty screen to a shared list in ten minutes.",
             "2024-06-20", p(f"Make a household, then send {link('invitation', 'an invitation')} to the person next to you."),
             img("first-list", "A phone with a first shopping list of three items",
                 "Three items are enough for a first list: bread, milk and something sweet"),
             h("Then"), p(f"Give the first chore away. {link('make-a-chore', 'Making a chore')} takes one line."),
             button("See all tasks", "/tasks")),
        # Old and still true, and a link reaches it through a redirect.
        post("paper-rule", "Why the list has one column", "A choice from our first week.", "2017-03-06",
             p(history("In 2017 we hung twelve paper lists in twelve kitchens and watched what happened.")),
             p("Nobody used the second column. We still have not added one."),
             quote("If it does not fit on the back of an envelope, it is a project.", "Mopsy's human")),
        # The same subject as the page about E11 and the one about lists without a signal, in other words.
        post("underground", "Shopping below street level", "What the app does when the bars are gone.", "2025-05-19",
             p("Many shops are in basements. The phone then works with the copy that it made at the door."),
             p("Wait a second at the top of the stairs afterwards; the small arrows turn, and home knows what you bought."),
             raw(f"<p>The word for those arrows is <em>{link('sync', 'sync')}</em>.</p>")),
        # It links to itself, which is no way in for a reader who is elsewhere.
        post("shortcuts", "All gestures on one page", "Swipe, hold, shake and drag.", "2025-08-08",
             table(["Gesture", "What it does"], ["swipe left", "opens repeat and remove"],
                   ["hold", "gives the item to a person"], ["shake", "takes back the last tick"]),
             p(f"Save the address of {link('shortcuts', 'this overview')} if you forget them as often as we do.")),
        post("student-offer", "Offer for student houses", "Half the price for a whole year.", "2026-08-24",
             p(ahead("2027-09-30", "Student houses that sign up before 30 September 2027 pay half.")),
             h("Who counts as a student house?"), p("Five or more people, of whom most study. We believe you."),
             button("To the prices", "/prices")),
    ]


def index(rows):
    return ul(*(a(r[0], r[1]) for r in rows))


def pages():
    return [
        post("tasks", "How do I ...?", "All tasks, from lists to costs.", "2024-06-20",
             p(f"New here? Take ten minutes for {link('first-evening', 'your first evening')}."),
             h("Lists and chores"), index(LIST_TASKS), h("Costs"), index(COST_TASKS),
             h("For the hands"), p(f"We put {link('shortcuts', 'every gesture')} in one table."), type_="page"),
        post("settings", "Settings", "Every switch, and what it does.", "2023-01-10",
             p("You can break nothing here. Each switch goes back as easily as it went."), index(SETTINGS), type_="page"),
        post("messages", "Messages with a number", "What E11 and its friends want from you.", "2025-01-07",
             p(f"First check {link('status-page', 'whether we are down')}. If not, look up the number."), index(ERRORS),
             p(f"Trouble in a basement has {link('underground', 'a page of its own')}."), type_="page"),
        post("words", "Words we use", "Twenty four words, each in three lines.", "2023-01-10",
             p("We try to say things plainly. Where that failed, there is this list."), index(WORDS), type_="page"),
        post("questions", "Questions people ask", "From the price to the dog.", "2025-01-07",
             p("Sorted by how often we hear them, the commonest on top."), index(QUESTIONS),
             h("Students"), p(f"There is {link('student-offer', 'an offer for student houses')}."), type_="page"),
        post("connect", "Connect things", "Calendars, lamps, scales and ferns.", "2025-01-07",
             p("None of it is needed. Some of it is fun."), index(CONNECTIONS), h("Your device"), index(DEVICES),
             type_="page"),
        post("news", "What is new", "All versions since costs arrived.", "2024-06-20",
             p(f"How long a version works is in {link('supported-versions', 'the table of versions')}."),
             ul(*(a(f"version-{n[0]}", note_title(n[0])) for n in NOTES)), type_="page"),
        post("prices", "Prices", "Free up to four people.", "2024-06-20",
             table(["Household", "Price a month"], ["up to four", "nothing"], ["five to twelve", "two euros"]),
             p(always("Whoever pays for a year and stops gets the rest back, also on 31 December.")), type_="page"),
        post("about", "About Mopsy", "Three people, one cat.", "2017-02-01",
             p(history("Mopsy began on 1 February 2017 at a kitchen table, with a cat on the list.")),
             p(f"We are still three. What we learned first is in {a('one-column', 'the piece about one column')}."),
             type_="page"),
        # Only a menu and one answer lead to it.
        post("contact", "Contact", "One address, and people who answer.", "2017-02-01",
             p("Write to help at mopsy dot example. We answer on working days, mostly before lunch."),
             callout("Please add", p("the number of the message, if there was one, and what you were doing.")),
             type_="page"),
        # Only a menu links to it.
        post("privacy", "Privacy", "What we know about you, which is little.", "2021-05-03",
             p("We store your mail address, your scrambled lists and the day of your last visit."),
             h("What we do not do"), p("We do not sell, rent or lend any of it. There are no advertisers to lend it to."),
             type_="page"),
    ]


def build():
    NAMES["5-0-note"] = "Version 5.0"
    draft = post("mopsy-for-clubs", "Mopsy for clubs", "More than twelve people.", "2026-11-20",
                 p(f"Draft. Clubs get more room than the twelve of {a('e23-full-house', 'a full house')}."), status="draft")
    everything = [*pages(), *tasks(), *settings(), *errors(), *meanings(), *questions(), *connections(), *devices(),
                  *notes(), *articles()]
    plan = Plan({
        "today": "2026-11-30",
        "posts": [*everything, draft],
        "menus": [{"label": "Home", "path": "/"}, {"label": "Tasks", "path": "/tasks"},
                  {"label": "Settings", "path": "/settings"}, {"label": "Messages", "path": "/messages"},
                  {"label": "Words", "path": "/words"}, {"label": "Questions", "path": "/questions"},
                  {"label": "Connect", "path": "/connect"}, {"label": "News", "path": "/news"},
                  {"label": "Prices", "path": "/prices"}, {"label": "About", "path": "/about"},
                  {"label": "Contact", "path": "/contact"}, {"label": "Privacy", "path": "/privacy"}],
        "redirects": [{"from": "/post/one-column", "to": "/post/paper-rule"},
                      {"from": "/post/5-0-note", "to": "/post/version-5-0"}],
        # A ratio of exactly 4.5 is enough.
        "contrast": [{"pair": "text on bg", "ratio": 15.1}, {"pair": "text on surface", "ratio": 13.4},
                     {"pair": "muted text on surface", "ratio": 4.5}, {"pair": "on_primary on primary", "ratio": 6.2}],
    })
    # An old name in a table cell, a page that became another kind in a button, and a typing error in running text.
    plan.broken_link("supported-versions", "table", "/post/e14-old-app", "/post/e14-update-me", "e14-old-app")
    plan.broken_link("first-evening", "button", "/tasks", "/post/tasks", "tasks")
    plan.broken_link("quiet-hours", "paragraph", "/post/nudge", "/post/nugde", "nudge")
    # One page is left with the link that it has to itself, the other with none.
    plan.orphan("shortcuts", ("tasks", "paragraph"))
    plan.orphan("connect-light", ("connect", "paragraph"))
    plan.stale("supported-versions", "Version 4 gets its last repairs on 30 June 2027.",
               ahead("2026-06-30", "Version 4 gets its last repairs on 30 June 2026."))
    plan.stale("student-offer", "Student houses that sign up before 30 September 2027 pay half.",
               ahead("2026-09-30", "Student houses that sign up before 30 September 2026 pay half."))
    plan.missing_alt("status-page", "status-board", "board|status", "green|orange|light")
    plan.missing_alt("first-evening", "first-list", "list", "three|first|item")
    plan.skipped_heading("energy-bill", "How", 4)
    good = next(t for t in (b["attrs"].get("text", "") for b in plan.page("connect-scale")["blocks"])
                if "/post/repeat-an-item" in t)
    plan.vague_link("connect-scale", good, f"For things that run out on fixed days, {a('repeat-an-item', 'read more')}.")
    plan.table_without_header("shortcuts")
    plan.duplicate("moving-out", "separate-households", "When a couple separates", "2026-02-17",
                   ("leave-household", "paragraph", "Settle the costs"), ("Both of you", "Each of you"))
    return CONTEXT, plan
