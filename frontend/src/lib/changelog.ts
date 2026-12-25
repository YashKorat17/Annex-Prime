// What changed in each version of AnnexOne, newest first: the Changelog page (/changelog) shows it. Every change to the app
// adds its lines here, under the version in the VERSION file (bumped for the change), so the page always says what the running
// version did. AnnexOne Desktop's own changes carry its version in desktop.
export interface Release { version: string; date: string; changes: string[]; desktop?: { version: string; changes: string[] } }

export const changelog: Release[] = [
 {
  version: '2.00', date: '2026-12-25',
  changes: [
   'Contacts: Upload .vcf brings in the contacts of a phone. Export or share your contacts from the phone as a .vcf file and choose it here. AnnexOne first shows how many are new, how many you already have and how many have no number, and adds them when you agree.',
   'Contacts: nobody is added twice. When a contact in the file is one you already have, by number, email or the same name, the two become one: a second number is added beside the first, and what was blank is filled in. A customer gets the new number on their own record. Nothing you wrote before is changed.',
   'Contacts: a person can now have up to 10 numbers.',
   'Statistics is one simple page in everyday words. The layers, models, error tables and other mathematics are gone from it: AnnexOne still works them out on the server and uses them, but you only see what comes of them.',
   'Statistics, Profit: today, the last 7 days, this month, this year or any dates, each beside the time just before it, with a chart.',
   'Statistics, Profit to expect: one figure for tomorrow, the next 15 days, the next 30 days or next month, instead of a different one from each method.',
   'Statistics: trending products and categories, top customers in the time you choose, and what to refill: what will finish, by when to order it and how much to buy. Tick the products and make the purchase orders from there.',
   'Statistics, Weight you may sell: the weight each product may sell in the next 30 days, from how it sells and where the MCX price is going, and whether your stock is enough.',
   'The purchase rate and wastage that profit is counted with are now set in one place: on the product, or for the whole metal in Settings.',
  ],
 },
 {
  version: '1.99', date: '2026-12-25',
  changes: [
   'Contacts: tags. Make your own words, such as Silver wholesaler or Gives credit, and put them on anyone in the list: customers, employees, retail buyers and the contacts you added. The Tags button makes, renames and deletes them.',
   'Contacts: search with a sentence. Write “silver wholesalers in Rajkot who give credit” or “couriers not in Surat”: AnnexOne picks out the tags, places and names in it, shows what it understood, and finds who fits. Spelling a word a little wrong is fine. When nobody fits all of it, the nearest show first.',
  ],
 },
 {
  version: '1.98', date: '2026-12-25',
  changes: [
   'Dies: a new page, under More apps, for all your dies. Each has a name, photos, a category from the CAD Designer and a code of its own that no other die has: type one, or leave it blank and AnnexOne gives the next (DIE-0001).',
   'Dies: link the CAD designs a die was made from and the products made with it. Scan a die, or open it, and its CAD files show with it, to look at or download. A product’s page lists its dies.',
   'Dies: take the photos from the linked CAD design. The photo is not stored a second time, the die shows the same one.',
   'QR codes are now printed for dies, on an A4 sheet or a label roll, and no longer for CAD designs: the QR code option left the CAD Designer and the design’s PDF. Stickers of a design printed before still work: they open the die made from that design.',
   'CAD Designer: only the CAD categories show there, in one box you can search, instead of a row of buttons.',
   'More apps is tidier: small buttons with an icon and a name, grouped under Sales, Stock, Design and making, Work, Planning, Insights, Files and printing, Business and AnnexOne.',
   'Roles your company made itself do not see Dies until you tick it: Settings, Team, Roles.',
  ],
 },
 {
  version: '1.97', date: '2026-12-25', changes: [],
  desktop: { version: '1.17.1', changes: [
   'The AnnexMart window is gone, and so is Open AnnexMart in the menu beside the clock. AnnexMart itself left AnnexOne in version 1.93, so they opened nothing.',
  ] },
 },
 {
  version: '1.96', date: '2026-12-25',
  changes: [
   'PDF Maker: dynamic links. Make a link of a brochure and send it instead of, or beside, the PDF: anyone who has it sees everything the PDF shows, in the same look. A new photo, rate or stock shows there by itself, and so does what you change in the brochure later. Copy, open, change or delete your links in the PDF Maker; the PDF carries the address too.',
   'Racks: the re-fill now shows on top of a rack only when the whole rack is at or under its low weight, and on the Racks page the same. A rack that is not low yet keeps it out of the way in its own Re-fill tab, beside its history.',
   'Racks, the Re-fill tab: product by product, all the temporary stock of the products this rack holds, to move over at any time.',
   'Racks: when a rack is low, temporary stock of the same product at the same or the nearest touch comes first. When none is near, all the temporary stock of that product shows.',
   'Messages in the corner leave by themselves again. On touch screens some stayed until they were closed by hand, and the one for a low rack never left; the button in the header still shows how many racks are low.',
  ],
  desktop: { version: '1.17.0', changes: [
   'After 5 minutes without a touch, a key or the mouse, AnnexOne shows a white screen with the rates of gold and silver in its middle (MCX, from Moneycontrol) and nothing else. Touch it to go back. It can be turned off under Desktop settings, General.',
   'No notification before you sign in. The computer’s own sign-in for printing stays when you leave AnnexOne, and the reminders came through it. They now show only while someone is signed in to AnnexOne here.',
   'Desktop settings, General: choose Apple’s font, SF Pro, for AnnexOne on this computer. It must be installed in Windows, as Apple does not let an app bring it; until then the closest one shows. Prints stay as they are.',
   'Less memory and less work for the computer: the window that prints opens for a job and closes after 10 quiet minutes, a window closed to the tray rests, and printers are looked up every 10 minutes instead of every minute.',
   'Security: a password goes to a server on the internet over HTTPS only, the computer’s sign-in is sent to your own AnnexOne server and nowhere else, and the key of the local API moved from the settings file to Windows Credential Manager.',
   'Images & PDFs, the page that made pictures and PDFs, is removed. Print jobs can still be saved as PDF, and brochures are made in the PDF Maker.',
  ] },
 },
 {
  version: '1.95', date: '2026-12-25',
  changes: [
   'A bill, payment or other entry is never saved twice when the internet drops while you save. The app sends it again by itself, and if you press Save again, AnnexOne sees that it is the same one and tells you it was saved the first time.',
   'Emails that AnnexOne sends in the background (reminders, dues, low stock, customer care answers) are no longer lost when the mail server is away or AnnexOne restarts: they wait and go out when it is back.',
   'When a price or news site or the mail server stops answering, AnnexOne leaves it alone for a short while instead of waiting for it again and again, so pages that use it stay quick.',
   'New photos of products and CAD designs are stored in the smaller WebP format, so they upload and open faster. Photos you already have stay as they are.',
   'The app itself downloads faster: its files are about an eighth smaller.',
   'While a list or a record is loading, the page shows its outline instead of the word Loading, so nothing jumps when it arrives, and pages change with a soft fade.',
   'Ticking a planner milestone, reading or archiving notifications, and deleting a contact, reminder or planner now show at once. If AnnexOne cannot save the change, it is put back and the page says why.',
   'The Annex Ecosystem page finds customers on AnnexOne quicker when you have many of them, and racks with many products save quicker.',
   'AnnexOne Desktop: the Notifications panel starts below the window’s own bar, so its title and its close button are no longer hidden behind it, and a message in a narrow window no longer comes up behind the bar. Pop-ups in Windows name what they are about, works due and older unread ones too.',
  ],
 },
 {
  version: '1.94', date: '2026-12-25',
  changes: [
   'You are signed out by yourself after 15 minutes without use, with a warning a minute before. While you work, in any tab, you stay signed in; a day’s sign-in still ends after 8 hours as before.',
   'More apps: Contacts, Processes, Melting Process and the CAD Designer moved there from the menu. A CAD designer’s own role keeps the designer in the menu.',
   'Notifications have a new look: a panel at the side with tabs, a filter for each kind, unread ones marked, and a menu to mark all read or archive them together.',
   'PDF Maker: choose how the pages look (cards, a list, big photos or a price list), how many photos of each product show, and use Edit on any product to change its name, text and details for this PDF alone and to pick and order its photos.',
   'CAD Designer: Select picks several designs at once, to give or take access, print QR codes, put them in a category, make a PDF, download or delete them.',
   'CAD Designer: every design has an ID of its own. Print its QR code on stickers for the dies, on an A4 sheet or a label roll, and scan a die to open its design.',
   'Categories have a default price. Set what a gram (or a piece) costs under Products → Add category, or Settings → Metal and weights: products without a purchase rate count their total cost and their profit in Statistics from it. CAD categories have a price too, for the cost of a design.',
   'Products: the list shows the total cost of the stock listed, and a product’s page the cost of its own.',
   'Expenses & Incomes, month by month: a financial year as bars or a table, each month against the one before it, and what the money went on by category. Pick a month to see its entries; a search looks through every month.',
   'Security: a computer left open or a tab closed without signing out no longer stays signed in for hours, and what categories cost is shown only to who may see it.',
  ],
 },
 {
  version: '1.93', date: '2026-12-24',
  changes: [
   'New: Contacts, in the menu under Sales. It lists everyone you have a number for, customers, employees and retail buyers, and there you add contacts who are none of these, such as a courier or a hallmarking centre. Search by name, phone, business or city, then call, WhatsApp or email.',
   'Statistics, day by day: sales returns are now counted and have a line and a column of their own, on the day the goods came back. They used to be taken silently off that day’s sales, so the day looked short.',
   'Statistics, By day: the invoices table shows invoices alone. The fine of retail bills was mixed into its sales.',
   'Statistics: a day without bills now shows as an empty day on the charts, and Last 30 days is 30 days, not 31.',
   'Statistics, Predictions: sales returns no longer disturb the forecast and its daily errors, and every tested day can be opened with what was sold, what was predicted and the difference.',
   'AnnexMart is removed: profiles, posts, reels, stories, follows, messages between businesses and the verified badge.',
  ],
 },
 {
  version: '1.92', date: '2026-12-24',
  changes: [
   'A private company held to selected devices now asks the owner about a computer signing in with AnnexOne Desktop too, as it does for a browser: accept it on a signed-in device, then sign in on the computer again. One held to only one device does not open in AnnexOne Desktop.',
   'AnnexOne Desktop: after 5 wrong M-Pins or passwords, switching to that company waits 15 minutes.',
   'Saving, editing or deleting a work, and turning an order into an invoice, now happen whole or not at all: if one part cannot be saved, the balances, stock, racks, commission and the order all stay as they were, and the message says why.',
   'A work done for a customer\'s process charges the customer the process\'s rate for each gram and piece again. Since version 1.63 it charged the rate once, whatever the weight and pieces. Open such a work and save it to correct its charge; a settled one stays as it is.',
   'A work whose charge to the customer is already settled can no longer be deleted by mistake: undo that settlement first.',
   'Statistics: the profit of works billed both by the gram and by the piece now counts both, and rates below one paisa are no longer rounded away.',
   'Racks: a gold or silver line with no weight left leaves the rack wherever it was sold from, even when pieces were still written on it.',
   'Signing in: changing or resetting a password now also ends sign-ins, M-Pins and AnnexOne Desktop computers that were just being set up with the old one, and wrong tries sent side by side are all counted.',
   'An M-Pin opens only its own person\'s companies. A company cannot be switched to with somebody else\'s M-Pin.',
   'Only your main device changes who may open a private company. A device that asked before you changed that can no longer be let in by the old question.',
   'Signing out other devices while you work in one company signs them out of that company. To sign them out everywhere, sign in with your account\'s password.',
   'The activity log now also shows changed passwords, saved and removed M-Pins, signed-out devices, the main device, who may open a company, and companies added or deleted. It never shows a password.',
   'A username can no longer look like a mobile number or a GSTIN, so a customer you look up by either is the real one. When a business is deleted, its username leaves your customers, and your bills never go to whoever takes that name next.',
   'The verified badge comes off when a business changes its name or GSTIN, until AnnexOne has checked the new one.',
   'Storage: a link you end, or a file you make private, stays closed even if somebody was downloading it at that moment. A link ends when the person who made it leaves or may no longer share the file. Nobody gets more rights to a file by moving it to another folder.',
   'Storage: the activity log no longer shows the names of private files to people who may not see them.',
   'Paying a reminder saves the reminder and its expense together, or neither.',
   'Plans: the number of people, companies and storage a plan includes is now checked everywhere, also when somebody is let in again.',
   'Customer care, chat, posts and reels: limits on how often one person can write, share or change something, so nobody can flood others with notices or push a reel up.',
   'While AnnexOne puts a whole backup back, the app asks you to wait a few minutes, so nothing saved in between is lost.',
   'The public Customer care page no longer offers to check a link, as shopping links were removed in version 1.35.',
  ],
 },
 {
  version: '1.91', date: '2026-12-23',
  changes: [
   'Database backups now include per-minute metal and MCX prices (metal_rates) and the backups list (backups). Device M-Pins (mpins), request logs (requests), and account or company password and firm M-Pin hashes stay excluded.',
   'Retail invoices now load their bills when you open the page directly (for example after switching companies).',
  ],
 },
 {
  version: '1.90', date: '2026-12-23',
  changes: [
   'New PDF Maker, under More apps: make a brochure of your products with their photos and details, then preview, download or print it. Bring in many products at once by category or by range group, or pick them one by one. You can also tick products on the Products page and press PDF brochure.',
   'You choose the title, paper, layout, how many products on a page, headings, colour, a cover page, and which details show: code, touch, weight and size ranges, stock, sale rate and more. Purchase rates never show.',
   'CAD designs go in a brochure too. A design without a picture gets one drawn from its STL or OBJ file, in gold, silver or rose gold, and you can keep it as the design\'s picture. For 3DM and STEP files, upload a picture in the CAD Designer.',
   'Statistics, Layers now opens on Process: for each piece of data you see what is collected, what it is related to, and what is predicted from it. Opening one shows its place in the process.',
   'Racks have a tab for Low racks, with a Fill button on each. Refill and Stock on no rack have tabs of their own and no longer show above the Single list.',
   'Purchase invoices: Create a rack makes a new rack and puts every product of the purchase on it, while making the invoice or later on its page. For only some products, tick them and choose New rack.',
  ],
 },
 {
  version: '1.89', date: '2026-12-22',
  changes: [
   'Bag weights keep their decimals: a 5.5 g bag shows as 5.5 on invoice PDFs, delivery slips, bills and labels, also when the metal shows its weights in whole grams. Weights entered in kg keep them too.',
   'Invoice and payment PDFs show the balance and the fine before the document again, beside the balance and the fine after it. They were left out since version 1.76.',
   'Purchase invoices: tick several products and send them to a temporary rack or a rack in one go, while making the invoice or later on its page. On a Pending invoice only the rack is noted; when you confirm it, the stock and the rack are updated at each product\'s touch. On a confirmed invoice the stock moves to the rack at once.',
   'Changing the touch of several ticked lines on a purchase now changes the touch their stock and rack are kept at too.',
   'Editing a saved product line with several bags shows every bag row again, the first one too.',
  ],
 },
 {
  version: '1.87', date: '2026-12-22',
  changes: [
   'AnnexOne runs on newer software underneath: the latest versions of the libraries, language tools, video converter and search store it is built with. Your records, passwords and M-Pins stay as they are.',
  ],
 },
 {
  version: '1.86', date: '2026-12-22',
  changes: [
   'Search (Ctrl+K): the grey letters that finish your word now sit level with what you typed, and belong to the highlighted result. Passing the mouse over the list no longer changes them.',
   'On phones and tablets search no longer shows the grey letters: tap the result instead.',
  ],
 },
 {
  version: '1.85', date: '2026-12-22',
  changes: [
   'Statistics has a new Layers tab, in three steps: Data, what is gathered; Relations, how it hangs together; and Predictions, what comes next and how far off it was. Each step has a database of its own and is built from the one before it.',
   'Data: how many days each customer takes to pay, who comes back and when, what each customer bought and the profit it brought in 7, 30, 90 and 365 days, how each one buys, the time from an order to its bill, top products and categories, the best months for sales and purchases, profit over time, and when each product ran out and at which nearest touch it was filled again.',
   'Relations: the category each customer goes for more than everyone does, what a refill does to sales and which customers it brings back, how your sales, your customers and new customers follow the MCX price, what the price did after a buying rush, and what each kind of news and each word was worth for the price, from 1 hour to a week.',
   'Predictions: the profit of the coming days, the MCX price, which customers are likely to buy, now and if MCX falls or rises, and who will buy if you fill an empty product again. Each prediction is written down, checked when its day comes, and its error corrects the next ones.',
   'MCX and world prices are stored every minute now, not every five. Outside trading hours they are stored too, marked as not trading; the Market rates chart draws those hours in grey.',
   'The app knows the trading hours and holidays of MCX, New York, London and Shanghai. Market rates says which are open, when MCX opens or closes next, and which holidays are ahead. Price predictions count trading days only.',
   'News of India and the world (gold, silver, MCX, markets, business, politics) is weighed against the price 1 hour, 4 hours, a day, 3 days and a week later. A paper\'s own name no longer counts as a word of its news.',
   'Deep Dive is a tab of Statistics; until now it could not be opened.',
   'A labour charge typed as a line of a retail bill no longer counts as kilograms of fine profit in Statistics.',
   'Predictions put down as "could not be checked" since 14 December are checked again.',
  ],
 },
 {
  version: '1.84', date: '2026-12-22',
  changes: [
   'The home page opens faster: who you are, its figures and its code now load together instead of one after another. Until the figures arrive you see grey bars, not zeros, and coming back to Overview shows it at once.',
   'Annex Reminder is no longer only for payments. Add a task, phone call, follow-up, meeting, delivery, renewal or birthday: it has no amount, you mark it done, and it can repeat and email you as a payment does. Filter by everything to do or by payments.',
   'Racks that a temporary rack can refill now stand at the top of the Racks page, marked Refill ready, and at the top of the low racks list in the header.',
   'A melting batch has two tabs, Planning and Melting, each as wide as the page, with larger boxes and a name over every box on a phone. The batch list has tabs too: All, Planning, Melting and Completed.',
   'Type a rate per gram or per kg: a switch inside each rate box changes it, on products, bills, payments, works, processes, retail prices and Statistics. Typed per kg, it shows the rate per gram it will be saved at. This device remembers your choice.',
   'Old products whose rate per kg had been typed into the rate per gram box now hold it per gram.',
   'Statements have small date buttons under the dates: today, last 7 days, this month, last month, last 3 months, this and the last financial year, and all. They are on customer, employee and metal statements, metal stock and pay slips.',
   'Search completes what you type: the rest of the nearest name or code shows in grey after your letters. Press Tab, → or End to take it, or tap it on a phone.',
   'New icons: a green tick badge marks products saved in your database, and save buttons show a tick.',
  ],
 },
 {
  version: '1.83', date: '2026-12-22',
  changes: [
   'A work with Remove the weight from stock ticked now takes only the weight you enter for each product off its stock. A product\'s return weight is kept on the work and no longer changes stock. A work saved before this follows the new rule once you edit and save it.',
   'When a work\'s product does not have enough stock, the form shows how much is short and lets you add that stock right there, as an invoice does.',
   'Products saved in your database show a green database icon in the product list, in the box once picked, and on the lines of a bill, on works, invoices, estimates, orders and retail bills. A name you only typed has no icon.',
  ],
 },
 {
  version: '1.82', date: '2026-12-22',
  changes: [
   'CAD Designer is a page of its own in the sidebar: designs as pictures with their code, category, weight, size and diamonds, in folders, with a New and a Downloaded list. The files stay in Storage and count to its space.',
   'The CAD Designer has its own design categories: add, rename or remove them under Categories, and upload straight into one. Search finds a design by its name, code, category or stone.',
   'Under People on the CAD Designer page you make a sign-in for a designer or a viewer: uploads designs, sees and downloads them, only sees them, or opens only the folders you choose.',
   'What you give a person on a folder or file can end by itself: after 5 minutes, 15 minutes, an hour, a day, 7 or 30 days.',
   'A file or folder can have several share links, each for a time (from 5 minutes), for one download, or both. Each one can be ended on its own, and the shared page says until when it works.',
   'Uploads and downloads are faster over long distances: the connection no longer slows down on a line that drops a packet now and then, and CAD files and documents travel packed when that makes them smaller. The upload bar shows about how long is left.',
   'AnnexOne can delete a file from any business\'s Storage in the master console. The business gets a notification with the file\'s name and the reason.',
   'Safer: a picture file that carries a script no longer opens as a page, backups ask the root account for its password again, and GSTIN, PAN, PIN code, bank details, tax rates, limits and metal names in Settings are checked before they are saved.',
   'Windows that were taller than a small laptop\'s screen now scroll, so their title and buttons stay in reach.',
   'Data of features removed long ago (shopping links, payment links, cloud sites and their orders) was backed up and removed from the server.',
  ],
 },
 {
  version: '1.81', date: '2026-12-21',
  changes: [
   'A product\'s stock on an invoice or estimate line now folds away: it shows only the Latest and Highest weight touches, and the touch the line took. Open it to see every rack group, rack and touch; it stays as you left it.',
  ],
 },
 {
  version: '1.80', date: '2026-12-21',
  changes: [
   'Statistics counts fine profit with the product\'s own purchase wastage and rates. Rates and wastages set in Statistics only fill in what a product has none of, so an old one saved there no longer hides the product\'s purchase wastage.',
   'Fine profit on a sales invoice line is now net weight × ((touch + wastage) − (stock touch + purchase wastage)), not the bill\'s fine rounded to whole grams.',
   'In Statistics, the missing rates list locks a rate or wastage the product already has: change it on the product.',
  ],
 },
 {
  version: '1.79', date: '2026-12-21',
  changes: [
   'The low racks alert marks a rack that a temporary rack can refill with a refill icon and the temporary rack\'s name; the header button shows the icon too.',
   'Picking a product on an invoice or estimate shows its stock: the total, the latest and the highest weight, then each rack group with its racks and their touches, and what is on no rack. Click one to take that touch and rack.',
   'Right-click or long-press a stock line there to add it to the bill or delete it from stock: from one rack, from what is on no rack, or the whole touch.',
   'Invoice PDFs and delivery slips print each line\'s bags as the number of bags and the weight of one bag (2 x 0.050), not only their total weight.',
  ],
 },
 {
  version: '1.78', date: '2026-12-19',
  changes: [
   'Trending categories are now updated directly in the database once a day in the background and delivered with the categories API, so the Products page no longer makes a separate request for them.',
  ],
 },
 {
  version: '1.77', date: '2026-12-19',
  changes: [
   'A rack page now shows which temporary rack holds stock to refill each short line, with its touch and weight, and lets you refill or dismiss right from the rack.',
   'Searching on the Racks page keeps matching refill suggestions and loose stock visible instead of hiding them.',
   'Settings → Racks adds a Nearest touch range (± %, default 3%) for temporary-rack refills: with range 2, a 55% touch matches stock from 53% to 57%.',
   'Refill suggestions now show an error message if they fail to load instead of hiding silently.',
  ],
 },
 {
  version: '1.76', date: '2026-12-19',
  changes: [
   'Racks suggest a refill from a temporary rack at the nearest touch of the same range when the same touch is not there (91.7 for a sold 91.6), and say which rack to take it from.',
   'A rack line whose stock reaches zero leaves the rack by itself, after a refill, a shift or a sale.',
   'Racks list the stock that sits on no rack, temporary rack or box, with the rack that already keeps that product; Place puts it there.',
   'Rack pages, refills and the rack scanner show each product by its name as it is now, so a renamed product shows its new name at once.',
   'Scanning a rack on a bill shows every product on it with each touch and its weight. Right-click or long-press a line to remove it from the rack and from stock.',
   'A product\'s stock at one touch can be marked unfinished: it is listed apart under Unfinished goods and is not offered on bills until marked finished.',
   'A product\'s stock at one touch can be deleted from its menu on the product page; racks holding it are emptied of it too.',
   'The product list marks trending categories with an arrow: those selling well above their own last 12 weeks.',
   'Search finds a record with all the words typed, in any order: "milan chain 1 line 24m" finds "24m 1 line milan chain", and stray letters no longer match.',
   'Profit counts fine the same way on invoices and retail bills: (touch + wastage) sold less (touch + wastage) bought. Retail profit shows its fine and its rupees.',
   'The profit forecast no longer runs far above what your sales have earned: it is held to your own margin of the last six months.',
   'Statistics has a Deep Dive: customers who come back for the same product and touch and when each is due, how your sales move with MCX prices, festivals ahead with their past lift, trending categories, and the news.',
   'The Deep Dive reads the news once a day, gold and silver and also the whole market, business and politics of India and the world, and weighs every word by how MCX moved after it.',
   'Festival dates come from the India holiday calendar each day, so forecasts know Diwali, Akshaya Tritiya and the others in every year ahead.',
   'Bills and payments open with only what every bill needs. Customer details, notes, balance before and after, phone or camera scan, rate by and take from rack show with a click or Alt+Shift+C, D, B, H, T, K (Alt+Shift+A all), and stay as you leave them.',
   'Press ? on a bill or payment for the shortcuts of that page.',
   'The weight check takes OK even when the weights do not match; the difference is shown.',
   'Going Back returns to the page as you left it, scrolled where you were, without loading the list again unless something changed.',
   'Weight ranges are set on Generate code only; the product form no longer shows them.',
   'Melting shows what each metal, fine or alloy row does to the mix as it is added, and the inputs by kind with what comes from fine stock.',
   'Invoice and payment PDFs show the balance after the bill and the live fine with its date and time; the balance before is left out.',
  ],
 },
 {
  version: '1.75', date: '2026-12-18',
  changes: [
   'AnnexOne keeps its data in MongoDB now, with indexes made for how each list and search reads it. Everything you had moves across as it is.',
   'Products set to be removed automatically are removed on time again; the hourly check had been skipping them.',
   'Online payments are gone: PhonePe, payment links, the payment settings, AnnexOne\'s payouts and buying a plan on the Plans page. To get a plan or change it, ask from Customer care. Payments you record in your books are as they were.',
   'A file in Storage can carry its size: X, Y and Z in millimetres, each one optional.',
   'A file with details makes a PDF sheet of its pictures, size, weight, diamonds and stones and description: PDF in its preview or its menu.',
   'A button that is waiting shows only the spinner, never its words beside it, and stays fully visible.',
   'Search finds the nearest matches too, so a name typed with a mistake still finds its record. Results 60% near or nearer show in full, the rest dimmed, and the nearest always in full; near matches show how near they are.',
   'The Melting page loads your products again; since version 1.73 it could not list them.',
   'AnnexOne no longer adds another Self employee each time it restarts. The extra ones are removed, and their works and wages move to the Self that stays.',
   'Changing a metal\'s fine decimals in Settings, or rounding open entries to them, now also corrects the metal stock of a payment that was edited earlier; it used to keep the old fine.',
  ],
 },
 {
  version: '1.74', date: '2026-12-17',
  changes: [
   'CAD designs are in Storage now. Upload a file and give it a category, code, notes, pictures and the stones it takes; the CAD designs and Wax Department pages open Storage.',
   'Storage has rights of its own for a role: see the files, upload and change them, download them. A CAD role can do all three, a wax role can see and download only. The New tab lists the CAD files nobody has downloaded yet.',
   'A private file or folder shows to the business owner and the root account only, and to the people given it by name.',
   'The owner can give one person a file or a folder of their own choosing: to see, to download, or to download once. A share link can also be for one download.',
   'A share link from Storage opens its file or folder; it opened Not found or the sign-in page before.',
   'Uploads are much faster: a file goes up in several pieces at the same time, and a piece that fails is sent again by itself. Downloads start at once in the browser\'s own download list instead of loading the whole file in the page first.',
   'Predictions, racks, Overview and the lists answer much faster: the data you work with is kept in the server\'s memory, only what changed is read again, and it is let go two minutes after you sign out or after 20 minutes without use.',
   'Settings → Printing has two sets of settings: Printouts, and PDF files you download, email or send. PDFs look like the printouts until you give them their own settings.',
   'Fine settings for every page: a custom page size, each margin in millimetres, text size and row height in per cent, room for paper with your heading already printed, signature and UPI QR code size, table lines, any colour, and the made-on line and page numbers on or off.',
   'A page\'s Instant Print can use one of your label APIs: pick the API and it prints with the label made on it.',
   'The Predictions button is gone from More apps.',
  ],
  desktop: { version: '1.16.0', changes: [
   'Label APIs have a tab of their own in Labels & layouts: each API with its data, the labels made on it, and Make a label.',
   'Make a label first: New label starts blank, and what it prints can be picked now or later in the designer.',
   'The designer\'s side panels can be dragged wider, and stay that way.',
   'Barcodes and QR codes in your labels follow the look set in AnnexOne (Settings → Printing), and print in the shape, edge and colour the designer shows; they printed as plain squares before.',
   'The top of a label is no longer cut: its print is kept 2 mm clear of the edge, where label printers start a little early or late. Printers → Label settings sets that space, moves the print up or down, and has Calibrate for a new roll.',
   'Variables you add to a layout are saved with it.',
  ] },
 },
 {
  version: '1.73', date: '2026-12-17',
  changes: [
   'Make your own roles: Team → Roles lists each part of AnnexOne, and a role sees or changes only the parts you tick. Add a member with a username and password, change their role, or give them a new password; each of these is in the activity log.',
   'CAD designs: a page for your designs, each with its CAD files (up to 200 MB a file), pictures, category, notes and the stones it takes by size.',
   'Wax Department: shows only the CAD files nobody has downloaded yet. A downloaded one leaves the list, and a new version of a file comes back to it. Make a role that opens only this page for your wax team.',
   'Label APIs: make the data a label needs yourself. Start from invoices, products, customers or any other list, then add fields from it, its customer and its lines: a delivery label can take the bill and the customer\'s phone and address. In AnnexOne Desktop it is one more kind of layout, and printing reads the newest data by itself.',
   'A record\'s page and its right-click menu print your own labels by name, beside its usual prints.',
   'Employee payments can be by weight too: type the weight and a rate and it adds to the amount, and the weight comes off what the employee holds. Tick This is fine and it comes off their fine instead.',
   'A phone connected with the scanner\'s QR code is disconnected as soon as the page that showed the code closes.',
   'Buttons show a spinner while they save or load, and a Preparing PDF window shows while a bill, statement or label PDF is made.',
   'The Overview and the first load no longer wait for the activity log and your printing computers: these load when they are needed, and printing computers again only when one changes.',
   'Backups: the daily backup is the database alone, the newest five are kept, and it can also go to your own Amazon S3. The database and the uploaded files each have their own download button.',
   'Gold and Silver pages and the general ones are kept apart in the code, and the last of the old server\'s files are gone.',
  ],
  desktop: { version: '1.15.0', changes: [
   'The label APIs you make in AnnexOne show in New layout as your own kinds of label, with their fields ready to place; the data is read fresh at each print.',
   'The site builder and AnnexOne Cloud are removed. Sites made earlier stay as files in the app\'s data folder.',
   'Buttons show the same spinner as the web app while they work.',
  ] },
 },
 {
  version: '1.72', date: '2026-12-16',
  changes: [
   'Every request to AnnexOne is now logged, reads too, with who sent it and how long it took. Activity log → Requests lists them 50 a page, newest first, slow ones in amber and red; the last 90 days show there and the server keeps them all.',
   'Each change in the activity log shows its latency: how long the request that made it took.',
   'The Overview loads faster: it no longer downloads every rack for the low rack alert (the server sends only the low racks), and the activity log reads only the page it shows instead of 2000 entries each time.',
   'Search results show the nearest matches in full and the rest dimmed, in the search window and in every list\'s search.',
   'A rack\'s History tab shows its past and current products only; the rack activity log table is gone from it.',
   'Retail profit in Statistics counts both parts: the metal, (retail touch + retail wastage) − (stock touch taken + the product\'s purchase wastage) at the bill\'s fine rate, and the rate, what the line charged besides its metal less the product\'s purchase rate.',
   'Settings → Metal and weights has a default profit rate and profit wastage for each metal, instead of sale and purchase rates and wastages: Statistics counts them as the profit of a bill line whose product is not in your products.',
   'Statistics keeps invoices and retail bills apart: Profit & ranges and Customers each show invoices or retail bills, with their own buyers, ranges and products.',
   'Statistics shows how many bills each range group and product was on; it showed 0 before.',
  ],
 },
 {
  version: '1.71', date: '2026-12-16',
  changes: [
   'Barcodes and QR codes print sharp everywhere: on labels, bills, PDFs and downloads they are drawn as shapes, not small pictures, so text and bars no longer blur on thermal and laser printers.',
   'Settings → Printing → General has Barcodes and QR codes: choose the barcode type, its text, height and bar thickness, the QR code\'s error correction and shape (squares, rounded or dots), the clear edge, the colours, and whether a downloaded QR code shows its text, with a sample of each.',
   'Two print shortcuts on every page that prints: Print (Ctrl+P) opens the print window with the document itself, never a picture of the screen, and Direct print (Ctrl+Shift+P) sends it straight to its printer through AnnexOne Desktop. Settings → Printing → Print shortcuts changes either key for this computer.',
   'Inside AnnexOne Desktop, Instant Print to that same computer prints at once without going round the server, and its own weighing scale or scanner reads straight into the page the moment it weighs. Readings still go to the server for your other computers.',
   'AnnexOne Desktop can read any of the business\'s data it is allowed (never change it), and a record now brings its related records: a customer\'s bills, payments and works, a bill\'s party, products and payments, a product\'s racks and bills.',
   'Label layouts get proper values from every record: a bill\'s total weight, net, fine, pieces, amounts, taxes, paid and due, its lines, the party\'s details and balance; a product\'s stock weights, touches and price; a rack\'s products.',
  ],
  desktop: {
   version: '1.14.0',
   changes: [
    'PDFs print much sharper: each page is drawn at up to 600 dots an inch for the printer instead of about 200, so small text and lines are crisp.',
    'The web app in AnnexOne Desktop prints on this computer at once and gets this computer\'s scale and scanner readings straight away, without the round trip to the server.',
    'Layouts: every variable of a layout\'s type shows in the designer, a record\'s related records come as lists to add as tables, and fields of the record show by name (record.weightMg).',
    'Layouts: a QR code or barcode can have its own colour, clear edge and, for a QR code, rounded or dotted modules.',
    'Studio: Product catalogue makes a proper brochure PDF: tick products (or all shown), choose the page, how many a page, the look, a title and footer, cover page and page numbers, and what each product shows (photo, code, category, metal and purity, weight, touch, price, QR code). Photos and details come from AnnexOne, and the PDF is saved at 300 dots an inch.',
   ],
  },
 },
 {
  version: '1.70', date: '2026-12-16',
  changes: [
   'The whole server is now one Rust program instead of a Go server beside a Rust one: the same pages, buttons and data.',
   'Faster and lighter on the same data: pages answer about 10% sooner overall, posts, reels and chat up to twice as fast, saving a bill about a fifth faster and editing one about twice as fast, and the server needs about half the memory.',
   'PDFs up to 20 MB can be sent in chat and by email (anything over 1 MB was refused before).',
   'A hashtag\'s posts leave out businesses you blocked, as the other post lists already did.',
  ],
 },
 {
  version: '1.69', date: '2026-12-16',
  changes: [
   'Faster record pages: an invoice, customer, payment, order, estimate, retail bill or product opens with just that record and what its page shows (the customer, their bills and payments, the products on its lines), instead of downloading every list first.',
   'The Orders, Estimates and Expenses & Incomes lists now load one page at a time from the server too.',
   'Forms and the other pages load only the lists they use, not all of them.',
  ],
 },
 {
  version: '1.68', date: '2026-12-16',
  changes: [
   'Much faster sign-in and lists: the Overview and the Invoices, Customers, Products and Payments lists now load one page (15 rows) at a time from the server, with search, tabs, filters, dates and counts worked out there, instead of downloading every record first.',
   'Other pages load the records they need the first time they open, then keep them up to date.',
   'The server keeps each business\'s lists in memory and updates them as records change, so pages and counts come back at once.',
  ],
 },
 {
  version: '1.67', date: '2026-12-15',
  changes: [
   'Invoices can be saved as Pending: a pending invoice moves no stock and leaves the customer\'s amount and fine as they are until you press Confirm invoice on it.',
   'The Invoices list has Pending, Confirmed and All tabs (All by default), with the number of pending invoices on the Pending tab.',
   'A confirmed purchase whose stock at a touch is already on later bills can no longer change that touch: a window lists those bills to change first.',
   'The invoice form no longer shows the price warnings that compared each line with earlier bills, or the returning buyer\'s earlier bills on retail invoices.',
   'Product auto-remove (Settings → Racks): small stock lines nobody used for a chosen time come off products and their racks by themselves, like rack auto-remove. A product can set its own weight on its form, and each removal shows in its History.',
   'A product\'s page has Print QR code and Download QR code, which ask which touch to print (or the whole product). A touch\'s code, scanned in Search, opens the product with that touch\'s stock only.',
   'Products page: Add category opens the category list right there, and every category shows as a tab.',
  ],
 },
 {
  version: '1.66', date: '2026-12-15',
  changes: [
   'Customers: new Receivable and Payable filters, sorting by fine (biggest first) or by name, and fine shown before the amount, since fine is the main figure in gold and silver.',
   'A customer\'s page lists their incomplete orders, with due dates and the orders already part invoiced.',
   'Orders: Unfinished, Completed and All tabs. Converting an order to an invoice now takes only the lines you choose; the rest stay on the order, and the order lists every invoice made from it.',
   'Racks: a new Temporary rack option. When a sale or shift empties part of a normal rack, the Racks page suggests refilling it from a temporary rack holding the same product and touch, and the refill moves the stock so both racks and the product stock stay in step.',
   'A rack\'s History tab is now its Activity log, and a rack page shows what it is short of since its last fill.',
   'AI insights rebuilt from scratch on one live book: totals of sales, retail and purchases, invoice profit in fine (invoice touch + wastage less stock touch + purchase wastage) and retail profit in rupees, profit by range group, product, day and customer (with each customer\'s range groups), for this financial year or any dates.',
   'Predictions merged into AI insights: one sales and profit forecast for every tab, with charts of actual against predicted, daily and weekly errors, accuracy and lean.',
   'Fixed a rack\'s total weight not changing when stock was added, shifted or sold through the racks screens; totals now always match the rack\'s lines.',
   'Market rates: MCX gold and silver, gold and silver futures, Comex gold and silver, USD/INR spot and platinum are read every 5 minutes and kept on the server, charted on the Market rates tab, and their effect on sales feeds the forecast.',
  ],
 },
 {
  version: '1.65', date: '2026-12-14',
  changes: [
   'Moved Scanner, Orders, Racks & Barcode Labels, Customer Care & Problem Reports, Metal Stocks, Expenses, Settings (account, firms, devices, M-Pins, team, audit, categories), and Desktop & Printing APIs to the Rust Axum service with zero warnings and optimized ScyllaDB queries.',
   'Added direct Caddy routing with unbuffered SSE streaming for live scanner, desktop job, and scale device input feeds.',
  ],
 },
 {
  version: '1.64', date: '2026-12-14',
  changes: [
   'Fixed Melting Process save error ("record value already exists") and all Rust ScyllaDB writes by decoding the full LWT [applied] result row accurately, and repaired existing melting batch indexes automatically.',
   'Upgraded Melting Process Part 1 to auto-suggest next required fine or alloy immediately after adding or editing any fine/alloy row, and Part 2 to load searchable products directly from the Products API.',
   'Hidden and disabled AnnexMart (Profile, Reels, Messages, Stories) while upgrading the platform; existing data stays safe.',
   'Replaced Qdrant with Redis 8.10 built-in RediSearch (BM25 + prefix + typo-tolerant fuzzy search) in a single Redis container with lower memory overhead.',
  ],
 },
 {
  version: '1.63', date: '2026-12-14',
  changes: [
   'Added Melting Process completely in Rust with two parts: melting weight & differences (auto fine/alloy suggestion and automatic metal stock deduction) and die/product planning with groups and historical Suggest mode.',
   'Shifted Storage, Works, Employees, Annex Reminder, and Planner to the high-speed Rust Axum service with direct Caddy routing, Redis live invalidation, ScyllaDB index optimizations, and background upload/reminder loops.',
  ],
 },
 {
  version: '1.62', date: '2026-12-13',
  changes: [
   'Moved all statistics, summary projections, reorder planning, pattern discovery, work-due scoring, and prediction algorithms into the dedicated Rust Axum service.',
   'Routed AI, forecast, model, work-due, reorder plan, and statistics summary API requests to the Rust service with updated server-side summary endpoints on the frontend.',
  ],
 },
 {
  version: '1.61', date: '2026-12-11',
  changes: [
   'Invoices and Payments no longer fetch fine history automatically when choosing a party; press Alt+F or click See previous fine to open the fine modal and load history only when needed, and PDFs now include the party’s live fine with exact date and time.',
   'Barcode Batches now support adding labels to existing batches, editing or deleting individual and multiple labels inside a batch, and marking batches as finished or not finished products with a clear Not finished product badge.',
   'Generate Barcode now separates Add to stock from Add to rack / box so purchase stock already in stock is not added twice, adds multi-select delete on generated labels and product barcode lists, and shows a compact toggle on Invoices to manually pick weight ranges when a product has barcodes.',
   'Optimized ScyllaDB label and batch queries and bulk inserts with dedicated indexes and cached batch totals for instant loading.',
  ],
 },
 {
  version: '1.60', date: '2026-12-11',
  changes: [
   'Added Barcode Batches in Generate Barcode and on Product pages: save weighed barcodes for a touch into a batch (one touch can hold many batches), view or print all barcodes in a batch at once, and delete batches.',
   'Reduced burst workspace refreshes in Generate Barcode and raised the API rate limit so continuous scale weighing and barcode generation no longer hit Too Many Requests.',
  ],
 },
 {
  version: '1.59', date: '2026-12-11',
  changes: [
   'Fixed updating a product’s informational weight ranges in the product form, and switched barcode label counts and range lists to real-time live matching against the product’s current weight ranges without storing static range IDs.',
  ],
 },
 {
  version: '1.58', date: '2026-12-11',
  changes: [
   'Stock, rack, and record removal errors now give a clear brief explaining what happened and which related documents or racks are holding or referencing the items.',
  ],
 },
 {
  version: '1.57', date: '2026-12-11',
  changes: [
   'Deleting or clearing stocked/boxed labels in Generate Barcode now automatically removes their weight from both product stock and the selected Box / Rack.',
   'Generate Barcode now checks configured weight ranges when generating weighed labels and suggests creating a product or adding a weight range when a weight falls outside.',
   'Fixed Remove from stock and product stock edits failing with a concurrent transaction conflict when a stale lock remained on a product or rack.',
  ],
 },
 {
  version: '1.56', date: '2026-12-11',
  changes: [
   'Product Generate Barcode now opens on its own full page (/products/:id/generate-code).',
   'Converting an order to an invoice now creates a With tax bill by default with a Tax bill option, and removes only invoiced products from the order while keeping left-out products in the order.',
   'Estimates now include all invoice fields (bill type, With/Without tax, rack picker, stock touch, affiliate partner, and supplier switching) without affecting stock or customer balance until conversion, and auto-remove when converted to an invoice.',
   'Rack detail pages now include a History tab showing past and current products alongside a chronological movement log.',
   'Changing a purchase touch or stored stock touch on an invoice now automatically updates stock and affected sales bills’ in-store touch, and opens a pop-up listing affected invoices.',
   'Annex Reminder alerts now appear in the topbar notification inbox with a spread-wave icon animation and Windows / desktop notifications.',
   'Product pages now support printing QR codes and barcodes for the whole product or a single stock touch, direct image upload on the view page, Instant Print and Adjust stock kept outer with Edit/Delete/Download QR & Barcode/Generate Barcode in More, and global Instant Print shortcuts (Ctrl+Shift+P / Alt+Shift+I) across all printable pages.',
   'Invoices and Payments now show the party’s live current fine with exact date and time alongside the last three fine changes (Before → After) in a clean compact view.',
  ],
 },
 {
  version: '1.55', date: '2026-12-10',
  changes: [
   'Generate Barcode now supports Store in Box / Rack (select an existing rack or create a new one, enter Rack / Box weight) and downloading or printing Box / Rack, Weight Group, and Product-wise labels.',
   'Removed the separate Weight range tab in Generate Barcode: weight ranges now show automatically in the With weight table, with inline range creation and a clear indicator for Weight → Sizes vs Size → Weights.',
   'Product weight ranges now support two types: one weight range with multiple sizes (Weight → Sizes) and one size with multiple weights or weight ranges (Size → Weights).',
   'Scanning a weighed barcode on an invoice now fills Gross weight, Bag weight, and Net weight with live auto-updating values that you can edit freely; when a product is added without scanning, you can manually pick or remove barcode stock by weight range.',
  ],
 },
 {
  version: '1.54', date: '2026-12-10',
  changes: [
   'Retail invoices now default to All time instead of This month.',
   'Product detail pages now organize Stocks & details, Racks, Range groups, Weight ranges, and History into separate tabs.',
   'Product table now shows category-wise tabs, and Categories support choosing a color for each category.',
   'Invoices and Payments now include a date range selector (Today, 7 days, This month, Last month, This year, All, or custom dates).',
   'Live rates (/liverates, MCX Futures on Overview, and Alt+R) are now gated to logged-in users with permission (root always has access), and Alt+R shows tabs to choose which price feed to view.',
   'AnnexOne Desktop topbar now shows a single + button that opens a new window instead of browser tabs.',
  ],
  desktop: {
   version: '1.13.0',
   changes: [
    'Added a Download folder option under Settings → General so users can choose where downloaded files are saved.',
    'Topbar + button now opens a real new AnnexOne window instead of in-page tabs.',
   ],
  },
 },
 {
  version: '1.53', date: '2026-12-07',
  changes: [
   'Search across every page, global search (Ctrl+K), and product pickers now returns only matching records instead of showing every product or record.',
  ],
 },
 {
  version: '1.52', date: '2026-12-04',
  changes: [
   'Work payments now keep their entered Weight on save so paying weight always removes it from the employee’s weight balance, statement, detail view, list, and PDF.',
   'Reconciled existing unfinished Difference + rate works (clearing whole-weight balances stored before return) and restored missing weights on earlier work payments.',
   'Employee work and payment forms now show Weight now and Weight after saving alongside the rupee balance.',
  ],
 },
 {
  version: '1.51', date: '2026-12-03',
  changes: [
   'Pages open much faster: smaller initial app download, in-memory compressed static assets, tuned TCP/HTTP keepalive connections, and instant first paint.',
   'Database lookups, categories, lists, and saves run faster at scale using covered index scans, singleflight list caching, record-level locking, and background workers for audit logs, live updates, and events (with Kafka removed).',
   'Typing names now lets you capitalize any letter in any word instead of forcing every letter after the first to lowercase.',
   'Difference + rate works no longer add the whole given weight to the employee’s weight balance before a return weight is entered; Fine (weight − return) is 0 while open and is stored only once return weight is entered.',
   'Employee work payments now include a Weight field when the employee tracks weight, updating their weight balance alongside Amount.',
   'Payments now include a Paid to customer option alongside Received from customer and Paid to vendor, so fine weight or money owed to a customer can be paid directly.',
  ],
 },
 {
  version: '1.50', date: '2026-12-02',
  changes: [
   'Saving invoices and other records is much faster, and busy periods queue smoothly instead of timing out.',
  ],
 },
 {
  version: '1.49', date: '2026-12-02',
  changes: [
   'Product page now keeps QR code options and Generate Barcode while removing Instant print barcode and Download barcode.',
   'Generate Barcode now separates Add labels (saves all weighed labels to the database and groups them into weight ranges when configured) from Add to stock (adds weight only to product stock).',
   'Products without weight ranges no longer show a Weight ranges section.',
  ],
 },
 {
  version: '1.48', date: '2026-12-02',
  changes: [
   'Custom product names typed on a work now always persist when leaving the field or closing the dropdown, even if the name matches an existing product or the dropdown closes before blur.',
  ],
 },
 {
  version: '1.47', date: '2026-12-02',
  changes: [
   'Typing a custom product name on a work (not in your products list) now saves automatically when you move to the weight field or save, so both database products and custom products work together without validation errors; ticking Remove the weight from stock removes stock only for database products.',
   'Employees with Difference + rate work now track a Weight balance alongside their Amount balance: opening weight, work difference weight, employee statement, detail view, list, and settlement.',
  ],
 },
 {
  version: '1.46', date: '2026-12-02',
  changes: [
   'Generate Code (Print label) can now add weight ranges directly to a product, create weight range barcodes that load all active pieces in that range when scanned, and optionally add generated weighed labels straight to product stock.',
   'Product view now shows only piece counts per weight range, backed by pre-aggregated O(1) counters for sub-10ms responses even with millions of generated labels.',
   'Scanner now lets you select which stock touch to send with a scanned product and reliably restarts the camera when switching tabs or windows.',
   'Pressing Esc anywhere (outside open dialogs or inputs) now navigates back, and AnnexOne Desktop includes Safari-style browser tabs (+ New Tab, Ctrl+T / Ctrl+W).',
  ],
  desktop: {
   version: '1.12.2',
   changes: [
    'Barcode and label printing now uses native Windows winspool RAW printing and non-blocking printer cache refreshes, eliminating multi-second PowerShell delays.',
    'Added right-click context menus in Layouts, the Layout Designer canvas, and the Print Queue.',
    'Fixed printed layouts clipping at the top edge by preserving configured margins and resetting print-mode page flow.',
   ],
  },
 },
 {
  version: '1.45', date: '2026-12-02',
  changes: [
   'Storage videos now reliably create 3 quality copies (original, medium 720p, low 360p) even when uploaded without a browser MIME type or with odd dimensions, and stream in bounded chunks after measuring internet speed on the initial chunk.',
   'Generate Code (Print label) auto-generate now requires the scale to return to zero before generating the next label, with a Generate / Wait for 0 status badge.',
   'Products can define informational weight ranges; generated weighed labels are automatically grouped into their matching weight range and removed automatically when scanned on an invoice (or manually from the product page).',
  ],
 },
 {
  version: '1.44', date: '2026-12-01',
  changes: [
   'Fixed duplicate Self (Company) employees being created and cleaned up existing duplicates.',
   'New Works no longer pre-select Self (Company); it now appears in the Employee picker only when searched.',
   'Work product return stock adjustments generate their stock reason automatically on the server without asking for a manual reason.',
   'Product view now includes a History tab showing all stock adjustments for that product.',
  ],
 },
 {
  version: '1.43', date: '2026-12-01',
  changes: [
   'Work products with Remove stock now accept optional product-wise return weights (synced with the work return weight): when entered, the return weight is kept as the returned weight and only the difference adjusts product stock with a reason; otherwise the given product weight is removed as before.',
   'Every company now includes a built-in default Self (Company) employee across all metals, selected by default on new Works and protected from deletion.',
   'Storage now supports reliable chunked uploads up to 2 GB (within account storage quota) so large videos do not fail mid-upload, with upfront storage space checks.',
   'More apps cards redesigned for clearer contrast, dark-mode support, section icons, and full readable descriptions.',
   'MCX price predictions and charts now follow the configured default MCX expiry contract instead of always taking the nearest expiry.',
   'Product stock and Adjust stock forms now include direct open COM port scale weight insertion (Scale button and F9).',
   'Private companies restricted to Selected devices now send a live login approval prompt with Block and Accept buttons to already signed-in owner tabs when an unselected device logs in with valid credentials.',
  ],
  desktop: {
   version: '1.12.2',
   changes: [
    'Reduced the titlebar address pill corner radius for a cleaner desktop frame look.',
    'COM port discovery now filters to working live ports only and automatically switches away from a dead port to a connected live port.',
    'Designer layout variables insert cleanly without pre-built field name prefixes, with an expanded font catalogue and custom font file uploads (.ttf, .otf, .woff, .woff2).',
   ],
  },
 },
 {
  version: '1.42', date: '2026-11-30',
  changes: [
   'All rates (works, invoices, retail prices, process steps, payment cuts, marginers, and employee costs) now support 3 decimal places.',
   'Work return weight and net weight can now exceed the given weight without any "up to" cap.',
   'Storage file uploads now send the session security token properly (fixing "Invalid security token"), and show upload and download progress bars.',
   'Storage images keep a small low-quality copy for fast grid previews alongside the original; videos transcode to medium and low quality copies and pick quality automatically based on your internet speed.',
   'Master console now opens the Storage limit dialog when clicking Storage on any account.',
  ],
 },
 {
  version: '1.41', date: '2026-11-30',
  changes: [
   'ScyllaDB performance tuned for high concurrency with prepared CQL queries, Redis-backed list version checks without full collection counts, single-partition index batches, and all MongoDB queries removed from the ScyllaDB branch.',
   'AI Insights, Predictions, Reorder, Models and Statistics now refresh at most twice a day (morning and afternoon IST) unless you explicitly ask to work them out again.',
   'Selecting a product on a sale invoice filters the Rack picker to only the racks that currently hold stock of that product.',
   'Statistics real profit now uses the wastage and rate actually billed on each invoice line against your saved purchase cost (for example 5.5% billed vs 4% purchase = 1.5%, even when saved sale wastage is 6%).',
   'Predictions now forecasts Statistics real profit and checks saved profit predictions against real Statistics profit outcomes and errors.',
  ],
 },
 {
  version: '1.40', date: '2026-11-28',
  changes: [
   'Switched the production database to ScyllaDB with every record, upload, AnnexMart post and prediction kept intact.',
   'Optimized list counts, name lookups, prediction checks, usage totals and missing database indexes for faster pages.',
  ],
 },
 {
  version: '1.39', date: '2026-11-28',
  changes: [
   'AnnexMart (profiles, posts, reels, stories, follows, likes, blocks and messages) has a database of its own, and so do the records of uploaded files (product, logo and signature images, post and chat media, Storage and print files). Everything already there moved across on its own; nothing was removed.',
   'Backups now hold everything: every database (the business books, AnnexMart, uploaded files\' records and statistics) and every uploaded file and folder, product photos and videos included. A backup from before still restores, each part into its own database.',
   'When you search a product on an invoice, the closest match comes first: an exact code or QR, then the name itself, names that start with what you typed, then the rest. Among equally close ones, the products you search for and pick most come first, then the ones on the most bills.',
   'Works suggest the rate for the employee you pick: a tap on their own last rates for that template, newest first, then what others are paid for it. A row of pieces fills in its rate once you type its name, from what that employee was last paid for it.',
   'A product\'s stock table has a Barcode button on each touch: it opens Print label at that touch, and the label\'s code carries it, so scanning it on a bill picks the touch too.',
   'Night mode: Settings → Night mode (or the moon button in the sidebar and on the sign-in page) turns the screen dark, or follows the device. Printed bills, labels and PDFs stay black on white.',
   'The success animation after a save now blows out small ribbons around the tick.',
   'Security: a company switch with an M-Pin no longer gives the whole account\'s rights when a password field is sent beside it; asking for a reset code by username no longer shows the account\'s email; and many wrong passwords from different addresses now rest the account for 15 minutes too.',
   'Signing out ends the session everywhere it is kept, and the master console\'s address keeps its own certificate without the old shop check, which had stopped answering.',
   'Removed what was no longer used: AnnexOne Cloud\'s runner (and its access to the server\'s Docker), its settings, unused pages, test files and leftover template files.',
  ],
 },
 {
  version: '1.38', date: '2026-11-28',
  changes: [
   'Press Alt+R on any page to see today\'s MCX Gold and Silver rates: Gold a 10 grams and Silver a kilogram, as MCX quotes them, with the other units, the day\'s change, open, high, low and previous close.',
   'Alt+Shift+G puts the MCX Gold rate, and Alt+Shift+S the Silver rate, into the field you are typing in: a gram or a kilogram, as each metal\'s weight unit is set. Save PDF stays on Ctrl+Shift+S.',
   'Payments and metal stock switch between received and paid, or add and remove, with Alt+Shift+R now (Alt+R opens the MCX rates).',
   'The dashboard\'s MCX card shows Gold a 10 grams first. Its Re-fetch Expiries button is gone: expiry dates are the same for every business and AnnexOne looks after them.',
   'AnnexOne keeps at least three MCX expiry dates of each metal. When one passes it fetches fresh ones by itself, and it checks for new contracts once a day.',
   'The master console has an MCX expiries tab: re-fetch the dates from Moneycontrol, add a date (checked with Moneycontrol first), remove one (it stays away even when Moneycontrol lists it again) and set the default contract every business\'s price follows.',
   'Every MCX quote Moneycontrol sends is stored whole in the database: bid and ask, open interest and its build-up, lot size, traded value and the rest, one record per trade.',
   'F10 (scale settings) shows whether the COM port is really open or closed: it reads the port again when it opens, and again a moment after you open or close the port.',
  ],
  desktop: { version: '1.12.1', changes: [
   'The COM port\'s Open or Closed in the web app (F10) now follows the port itself: AnnexOne Desktop tells AnnexOne once the port has really opened or closed, not before.',
   'Opening the port again right after closing it, or with other settings, no longer shows it closed for 5 seconds.',
  ] },
 },
 {
  version: '1.37', date: '2026-11-28',
  changes: [
   'A success animation plays when you save a record or issue an invoice, and every success message shows a tick that draws itself.',
   'New Predictions page (More apps → Insights): your sales and the MCX price predicted for tomorrow, the next 15 days, next month and the next 30 days, each with a likely range. Each span blends several models, weighted by how right each has been for that span.',
   'Every prediction is saved and checked once its days pass: achievements, errors and accuracy by span, and what each result shows corrects the next predictions.',
   'Predictions show what the MCX price does to your sales: how much less you sell when metal is dearer, sales on days the price rises or falls, sales by price band, and which purity, wastage, labour rate and products sell more when the price is high or low.',
   'The server stores the MCX Gold and Silver price every trading hour, with the last two years filled in, all in rupees a kilogram.',
   'The dashboard shows live MCX Silver and Gold nearest-expiry futures prices, both a kilogram, with expiry dates that refresh by themselves when contracts roll over.',
  ],
 },
 {
  version: '1.36', date: '2026-11-28',
  changes: [
   'Fixed server build errors and frontend accessibility/state warnings left after removing Links and AnnexOne Cloud.',
  ],
 },
 {
  version: '1.35', date: '2026-11-28',
  changes: [
   'Links and AnnexOne Cloud have been removed across the API, web app and desktop shell.',
   'Storage is now available under More apps → Files → Storage to store files, videos and folders and share them by link, with a 200 MB default limit, per-plan and per-account limits set by root, and unlimited space for root.',
   'Orders reaching their due date, Planner milestones and overdue Works past their predicted completion time now coordinate with Annex Reminder to generate and close reminders.',
   'Clicking Back now navigates to your last visited page.',
  ],
  desktop: {
   version: '1.0.1',
   changes: [
    'Added an Image, Picture & Video Editor in the desktop hub with studio assets, micro-level color/crop/draw tools, video trimming, frame capture and export.',
   ],
  },
 },
 {
  version: '1.34', date: '2026-11-28',
  changes: [
   'Plain white background and black text are back across the app.',
   'Save & Print button on invoices and other forms now renders cleanly as a single menu button, and every printable page (invoices, retail bills, estimates, orders, payments, expenses, metal stock, employees, works, wages and racks) offers Save & Print when saving new data.',
   'Underline tabs (Annex Ecosystem, Retail, Records, Links, Care, Master, Settings) no longer show a grey pill background behind them.',
   'Full-screen product photos in AnnexOne Desktop now sit below the title bar so the close and zoom buttons are never covered.',
   'Take from rack camera scanner in invoices keeps scanning until a rack QR code or code matches (case-insensitive) and fills the rack field.',
   'Retail buyer details now include both City and State in a cleaner two-column layout, remembered across retail bills and shown in lists and exports.',
  ],
 },
 {
  version: '1.33', date: '2026-11-28',
  changes: [
   'AnnexOne Cloud: put your own website live on its own address, such as shreeram.one.anxme.in, with HTTPS. Build it your way (Next.js, SvelteKit, Nuxt, Astro, Vite, any Node.js server, or plain HTML) with its own backend and database, and upload it from AnnexOne Desktop.',
   'Uploading goes in clear steps: choose the project folder, Upload, Check (the server tells you the framework, how it installs, builds and starts, and anything that stops it), then the Build button appears. The build runs in a sandbox with its log on screen, and when it finishes a success message shows your site live.',
   'Your site takes from AnnexOne only your public products and your business details, live, at /_annex on its own address (company, products, categories, product photos). Orders, payments and buyers’ accounts are your site’s own.',
   'Each site has limits like a small private server: disk, memory, CPU, bandwidth a month, upload size and build time. An account has one site; the root account any number. Root sets each site’s limits (and whether its server may reach the internet) in the root console’s new Cloud tab, and can stop, start or delete any site.',
   'New Cloud page (More apps → Online → Cloud site): your site’s steps, usage against its limits, the build and server logs, its environment variables (kept sealed, never shown again), restart, stop, its address and name, and how to read your products from your site.',
   'The site builder’s templates that shopping links showed are gone, with their pricing rules and payment settings on the server: no new shopping link is made. Shopping links made before keep their orders and tracking pages; Links now points you to AnnexOne Cloud.',
   'A cleaner look everywhere: a soft grey canvas with white cards, a refined sidebar and header, quieter tables with a hover line, rounder cards, a calmer account menu and toasts, and pages that fade in.',
   'In AnnexOne Desktop the title bar has a rounded address bar in the middle, as in Safari: a lock while the connection is secure, the page’s title and the server. Click it to copy the page’s address.',
  ],
  desktop: { version: '1.12.0', changes: [
   'AnnexOne Cloud page: pick your project folder, upload it (node_modules, build output and .env files stay behind), see the check, press Build, follow its log live, and get a success message with your site’s address. Restart, stop, env variables and logs are on the same page.',
   'The site builder now makes a whole app: your pages as a Svelte app with its own Node.js backend and SQLite database (buyers’ accounts, cart, orders, Razorpay on your own account, your forms and tables, an /admin page). Publish it to AnnexOne Cloud, save it as a project folder (with Dockerfile and README), or deploy it to any Linux server over SSH.',
   'Images & PDFs (the Studio): make and edit pictures end to end (crop, flip, turn, brightness, contrast, colour, blur, black and white, sepia, rounded corners, shadows, and take a plain background away), with text and shapes. Ready-made product cards, sale banners and product catalogues from your AnnexOne products. Save as PNG, JPEG, WebP or a PDF.',
   'The title bar shows a lock and the page in a rounded address bar, as in Safari.',
  ] },
 },
 {
  version: '1.32', date: '2026-11-27',
  changes: [
   'Retail bills remember your buyers: start typing a name or phone number and the buyers you billed before drop down under the box, with their city, how many bills and what they still owe. Pick one (arrow keys and Enter, or a tap) to fill the whole buyer. A full phone number you billed before fills the name and city by itself and shows the buyer’s earlier bills and any amount still owed. City suggests the cities on your earlier bills.',
   'Photos upload faster and smaller: each photo is read once and its full and small copies are made side by side, product photos go up three at a time with a count (Uploading 2 of 5…), and the camera’s hidden details (such as where a photo was taken) are left off.',
   'Lists with many photos load lighter: photos below the screen load only as you scroll to them, and a business’s logo or an AES signature is found at once however many businesses and bills the server holds.',
   'Large figures stay readable: amounts in crores and counts in millions shrink to fit their tile on every page (Retail, Records, Statistics, Overview, Reminders and more) instead of running out of it.',
  ],
 },
 {
  version: '1.31', date: '2026-11-27',
  changes: [
   'Invoices: Type (Sales, Purchase, Sales return, Purchase return) no longer runs over With tax / Without tax. A row of choices that does not fit now wraps onto a second line, on every page, in place of spilling over the field beside it.',
   'Invoices, estimates, orders, retail bills and payments: the summary sits beside the bill from 1280px wide; on narrower screens it goes below, so the bill’s fields and lines get the whole width. The fields of a bill and of payment rows now size by the room the bill really has, not by the screen: at 1024px they were squeezed to a few letters wide.',
   'Bill lines: the rack field is never too narrow to search, labels with a scale or To fine button beside them wrap instead of running over, and the Bags column shows only when a line has bags.',
   'Overview and Statistics: amounts in lakhs and crores stay inside their tiles; four tiles a row from 1280px, two below that. The general rate and wastage row on Statistics fits any width.',
   'Annex Ecosystem: its tabs scroll sideways on a phone instead of running off the screen. A payment row’s note no longer runs two sentences together.',
   'Products: click or tap a product’s photo (in the list, on its page, in its form or in the scanner) to see it full screen. Arrows, a swipe or the strip below go through its other photos; click the photo to see it at full size, and Escape closes it.',
  ],
 },
 {
  version: '1.30', date: '2026-11-27',
  changes: [
   'Faster everywhere, most of all far from the server (India to Europe): after a save, a change on another device or a lost connection, the app now loads only what changed since, not every record again. Opening the app loads each list in one request, with the team and the activity log alongside.',
   'Lists that did not change since they were last loaded come back at once, from the server’s memory.',
   'A busy server now answers in turn instead of slowing every request until they fail; the app asks again by itself a moment later, and a busy server no longer signs anyone out.',
   'The AES page, Discover, sign-up, a new company and a business’s phone number linking to others’ customers no longer read every company’s records; the server starts in seconds, and backups, search and its database checks no longer keep the server busy.',
  ],
 },
 {
  version: '1.29', date: '2026-11-27',
  changes: [
   'AI insights with every model (the sales and profit forecasts, patterns, reordering and the analytics engine) is now for the root account and the people it lets in, one by one, in the root console (Users and accounts → Everyone → AI insights).',
   'Everyone else has Statistics in its place: Statistics & Profit, Demand and Customers, with no forecast. The server sends them no more than that.',
   'Rack labels printed with your own layout now fill the rack’s products: a products table (name, code, QR code, group, touch, weight, pieces, one row for each product and touch), with the rack group, the number of product lines and the touch range.',
   'AnnexOne Desktop’s API has its own address, /api/desktop/, in a clear order: signing in, this computer, print jobs, layouts, data, scales and ports, sites. Desktops installed before keep working at the old address.',
   'New for AnnexOne Desktop’s designer: the data API lists what each record sends a layout, so a layout can be tried with a real record.',
  ],
  desktop: {
   version: '1.11.0',
   changes: [
    'Designer → Variables → From AnnexOne: pick where the values come from (products, racks, bills, payments, works, customers…) and a record, and see every value the API sends this layout from it. The page draws and test-prints with them; a value the layout type does not list can be added as your own variable, a list as a table.',
    'The designer offers only the variables AnnexOne really fills: rack labels no longer offered a products list that never came. Rack labels now get their products from the server.',
    'Talks to AnnexOne at its new desktop address (/api/desktop/), and to servers not yet updated at the old one, by itself.',
   ],
  },
 },
 {
  version: '1.28', date: '2026-11-27',
  changes: [
   'AI → Patterns: the repeating patterns in your sales and profit (days of the week, weeks of the month, months of the year, and festivals: Dhanteras and Diwali, Akshaya Tritiya, Navratri, Karva Chauth, Raksha Bandhan, Gudi Padwa) are each learnt from older days and checked on newer days they never saw. Only a pattern that made those predictions better is used; the rest show why not (no clear effect, made predictions worse, or too little history yet). Every day’s check is kept in the statistics database, with how often each pattern passed and failed.',
   'The sales and profit forecasts and the product demand use the checked patterns: a festival just past no longer lifts the forecast for the weeks after it, a festival coming lifts the days it falls on, and demand is scaled by how the next 30 days differ from the last eight weeks, not by the season a second time.',
   'Statistics loopholes closed: this month’s forecast no longer counts today’s sales twice; months of the year are measured against your growth, so a business that grew is not read as seasonal; stock cover days follow the corrected demand; the customer forecast is checked against what known buyers bought (walk-in bills without a name or phone made it look too low) and learns from its own uncorrected figure; returns no longer count as negative demand; a prediction that can never be checked no longer blocks the rest; customer lists count every buyer, matched by phone to their account.',
   'Statistics: the average bill counts buyers by account, phone or name, not every walk-in bill as one customer.',
   'Every table in the app is a shadcn table that scrolls sideways inside its box on a phone; plain buttons (show all, links in text and tables, small icon buttons, filter chips) are shadcn buttons; the logo’s sliders are shadcn sliders.',
   'Links → shopping link: Open the site builder (in AnnexOne Desktop), or get AnnexOne Desktop to build a site.',
   'Shop sites can have pages of their own (about.html, contact.html…), their own database tables (lists that show on the site, and forms whose answers come to you), countdowns, videos (your own or YouTube) and maps.',
  ],
  desktop: {
   version: '1.10.0',
   changes: [
    'A new site builder in its own full-window editor: the page is drawn as visitors see it, at a computer’s, tablet’s or phone’s width; click a section to change its words, pictures, colours, space, width, alignment and motion beside it; add sections from the library by a click or by dragging them onto the page, and reorder them by dragging the layers. Undo and redo (Ctrl+Z, Ctrl+Y), duplicate (Ctrl+D), delete, and every change saves by itself.',
    'Sites have pages (each with its own address, title and description, in the menu or not), six looks to start from, text and heading fonts, button styles, your own CSS and head lines, and new sections: text, picture and text, call to action, countdown, numbers, questions and answers, picture, logos, video, map, space, a collection from a table and a form into a table.',
    'Starters for a new site: Jewellery shop (Home, About and Contact with offers, questions and an enquiry form), Catalogue, Bridal and festive (with a booking form), and Blank.',
    'Database: each site has its own SQLite database. Design tables with typed columns (text, number, yes/no, date, picture, email, phone, web address), fill their rows in a grid, open a SQLite file made elsewhere into it, save it as a .sqlite file, and run read-only SQL on it. A table can show on the site and take visitors’ answers through a form; Answers shows what visitors sent on every link that shows the site, and copies it into the table.',
   ],
  },
 },
 {
  version: '1.27', date: '2026-11-26',
  changes: [
   'Products have their barcode back beside the QR code: Download barcode and Instant print barcode (in a product’s More menu and on its row’s right-click menu), with the built-in 50 × 25 mm barcode label. The barcode holds the product’s QR code value: its code, or the barcode saved on it.',
   'The camera scanner reads QR codes again where the browser has no barcode reader of its own (Windows, AnnexOne Desktop, iPhone): the server now lets its decoder start, and a scanner that cannot start says so instead of reading nothing.',
  ],
  desktop: { version: '1.9.2', changes: ['The product barcode label is back. A product layout of your own stands in only for AnnexOne’s default product label (the QR label), so Instant print barcode always prints the barcode label.'] },
 },
 {
  version: '1.26', date: '2026-11-26',
  changes: [
   'Every user has a username: a new team member is added with one, and an account made without one chooses it before going on.',
   'Statistics: the sale and purchase rates and wastages saved there count profit only; the product’s own rates and wastages, and what bills fill in, no longer change.',
   'Works: a tab for each employee, with how many of their works are unfinished; New work from an employee’s tab starts with that employee.',
   'Products print only their QR code, three ways: Download QR code, Instant print QR code and Print label (with or without weight). The barcode label and other print choices are gone.',
   'Settings → Printing has a Products page: the layout, computer, printer and copies Instant print QR code uses, and the label size Print label prints at.',
   'Settings → Printing: label pages (Racks, Products) and pages sent to a label or receipt printer no longer offer a sheet’s page size, orientation, margins or text size; their layouts list only label (or receipt) layouts.',
   'The camera scanner reads barcodes too (EAN, UPC, Code 128, Code 39 and more) as well as QR codes; a product’s QR code field can hold the barcode already on it.',
   'This Changelog page: every version and what it changed.',
  ],
  desktop: { version: '1.9.1', changes: ['Product layouts: one product label (the QR label) that Instant print QR code prints with, or your own layout for products in its place; the built-in barcode label is gone.'] },
 },
 { version: '1.25', date: '2026-11-26', changes: ['Statistics and profit inside AI insights, with general defaults, 1, 2 and 6 month ranges, profit forecast charts, and forecasts that learn from their errors and patterns.', 'The latest shadcn-svelte components across the app.'] },
 { version: '1.24', date: '2026-11-26', changes: ['Shop sites get search engine pages (SEO).', 'Shop accounts live in each shop’s own SQLite database.', 'Settings rebuilt with shadcn components; clean-up.'] },
 { version: '1.23', date: '2026-11-26', changes: ['Scale controls on F9 and F10, layout sync and selection, quicker precise labels with weight, metal precision.'] },
 { version: '1.22', date: '2026-11-25', changes: ['Shops with customer accounts, a Trending now grid and four order steps.', 'Received and Sent orders, with orders from links.', 'A company password and an emailed code on registering; three device choices for private companies.'] },
 { version: '1.21', date: '2026-11-25', changes: ['Delivery slips.', 'A UPI QR code at the retail counter.', 'A company type on new companies; M-Pins added from inside each company.'] },
 { version: '1.20', date: '2026-11-25', changes: ['Retail and wholesale shopping links as full stores.', 'Split payments on AnnexOne’s PhonePe account.', 'AnnexMart only inside the app.'] },
 { version: '1.19', date: '2026-11-25', changes: ['AnnexMart on its own address.', 'PhonePe payment links and plan checkout.', 'AnnexOne Desktop label layouts with auto-print and add to stock.'] },
 { version: '1.18', date: '2026-11-25', changes: ['AnnexMart: profiles, reels and messages, with public pages, likes, blocks and a verified badge.', 'Expenses and incomes.', 'AES invoice acceptance; picking many invoice lines at once.'] },
 { version: '1.17', date: '2026-11-24', changes: ['Product labels with the weight from the scale.', 'A password for each company, and private companies.', 'General counted by the piece.'] },
 { version: '1.16', date: '2026-11-24', changes: ['Follows and follow back; messages between businesses; ranked reels; videos of any length.', 'The old AnnexOne Shop removed.'] },
 { version: '1.15', date: '2026-11-24', changes: ['Each print page lists only the details it prints; the logo moves to Business.', 'States picked from a list; AES by business; metal stock day by day; bills settle by payments; customer dues notify.', 'Business profiles with posts, reels and stories; sign out of all devices.', 'Fine kept to the metal’s decimals, so bills, statements and balances add up to what they show.'] },
 { version: '1.14', date: '2026-11-23', changes: ['Print settings page by page; products show on links and the shop.', 'Scan racks on bills; the phone scanner beeps and asks.', 'AnnexOne Desktop shows by name with its own title bar; plans open Instant Print, layouts, scale and scanner one by one.'] },
 { version: '1.13', date: '2026-11-23', changes: ['A customer’s fine shows receivable in green and payable in red.', 'Orders convert to an invoice step by step.'] },
 { version: '1.12', date: '2026-11-21', changes: ['Long bills printed two a page get a full portrait page.', 'Invoices warn of short stock when issued, and fill it.', 'AnnexOne Printing is now AnnexOne Desktop.'] },
 { version: '1.11', date: '2026-11-21', changes: ['Planner, order reminders and converting orders.', 'Instant Print checks a computer is online; M-Pins last 60 days.'] },
 { version: '1.10', date: '2026-11-20', changes: ['The analytics engine feeds the AI page’s own tabs.'] },
 { version: '1.9', date: '2026-11-20', changes: ['The analytics engine on the AI page; every AI tab explains its numbers.', 'A second tab no longer signs out the first.'] },
];
