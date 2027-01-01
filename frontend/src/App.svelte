<script lang="ts">
 import { onMount, tick, untrack } from 'svelte';
 import { MediaQuery } from 'svelte/reactivity';
 import { keyName, printKeys } from '$lib/printkeys.svelte';
 import { ArrowLeft, Search, Plus, Menu, LogOut, PanelLeft, ChevronRight, Keyboard, MonitorCog, Settings as SettingsIcon, ShieldAlert, Monitor } from '@lucide/svelte';
 import { Button } from '$lib/components/ui/button';
 import { Input } from '$lib/components/ui/input';
 import { NativeSelect } from '$lib/components/ui/native-select';
 import { Toaster } from '$lib/components/ui/sonner';
 import PreparingPDF from '$lib/components/general/PreparingPDF.svelte';
 import { toast } from 'svelte-sonner';
 import * as Dialog from '$lib/components/ui/dialog';
 import * as Alert from '$lib/components/ui/alert';
 import * as ToggleGroup from '$lib/components/ui/toggle-group';
 import { WorkspaceStore } from '$lib/workspace.svelte';
 import { api, hasSessionHint, onSignedOut, type AffectedInvoice, type Reply } from '$lib/api';
 import { route, go, goBack, canGoBack, leave, leaveGone } from '$lib/router.svelte';
 import { desktop } from '$lib/desktop';
 import { sparing, watchLinks, whenFree } from '$lib/ahead';
 import { listAhead } from '$lib/listpages.svelte';
 import { authPages, authTitles, canonical, isWorkspacePath, nextPath, sitePages, siteTitles, pageTitles, view as viewOf, type View } from '$lib/routes';
 import { industryOf } from '$lib/industry';
 import { accessLabel, roleLabel, featureLabels, canLiveRate, hasFeature, kindFeatures, pageFeatures, canRead, canSettle, canWrite, kindLabels, kindPath, metalsOfRecord, printsPDF, isImitation, hasDeliverySlip, settingsOf, unitOf, dateLabel, percent, invoiceTypes, kinds, type Kind, type ERPRecord, type User, type Metal } from '$lib/types';
 import { gates, loadSiteFlags } from '$lib/gates.svelte';
 import { patterns } from '$lib/validate';
 import type { AfterSave } from '$lib/rowmenu';
 import { tabBar } from '$lib/menu';
 import { outside, closeOnTabOut } from '$lib/outside';
 import { lazy, type PageCode } from '$lib/lazy.svelte';
 import { celebrate, success } from '$lib/success.svelte';
 import { printAsk } from '$lib/printoptions.svelte';
 import PageSkeleton from '$lib/components/general/PageSkeleton.svelte';
 import { bootDone } from '$lib/boot';
 import { calm } from '$lib/flight';
 import { softPhotos } from '$lib/photos';
 import { imageView } from '$lib/imageview.svelte';
 import { pageOpensFor } from '$lib/roles';
 import { firstPage } from '$lib/menu';
 import { appVersion } from '$lib/api';
 import { masterUrl } from '$lib/site';
 // Route and modal components load dynamically on first use so the initial landing/shell chunk stays minimal.
 const SidebarView = lazy(() => import('$lib/components/general/Sidebar.svelte'));
 const FirmUnlockView = lazy(() => import('$lib/components/general/FirmUnlock.svelte'));
 const AuthPageView = lazy(() => import('$lib/components/general/AuthPage.svelte'));
 const DashboardView = lazy(() => import('$lib/components/general/Dashboard.svelte'));
 const RecordsView = lazy(() => import('$lib/components/general/Records.svelte'));
 const RecordFormView = lazy(() => import('$lib/components/general/RecordForm.svelte'));
 const RecordDetailView = lazy(() => import('$lib/components/general/RecordDetail.svelte'));
 const ProductLabelsView = lazy(() => import('$lib/components/general/ProductLabels.svelte'));
 const CustomerStatementView = lazy(() => import('$lib/components/general/CustomerStatement.svelte'));
 const EmployeeStatementView = lazy(() => import('$lib/components/general/EmployeeStatement.svelte'));
 const ActivityLogView = lazy(() => import('$lib/components/general/ActivityLog.svelte'));
 const TeamView = lazy(() => import('$lib/components/general/Team.svelte'));
 const SettingsPageView = lazy(() => import('$lib/components/general/SettingsPage.svelte'));
 const GlobalSearchView = lazy(() => import('$lib/components/general/GlobalSearch.svelte'));
 const McxRatesView = lazy(() => import('$lib/components/commodities/McxRates.svelte'));
 const RackAlertsView = lazy(() => import('$lib/components/general/RackAlerts.svelte'));
 const SuccessBurstView = lazy(() => import('$lib/components/general/SuccessBurst.svelte'));
 const PrintOptionsView = lazy(() => import('$lib/components/general/PrintOptionsDialog.svelte'));
 const ImageViewerView = lazy(() => import('$lib/components/general/ImageViewer.svelte'));
 const NoticesView = lazy(() => import('$lib/components/general/Notices.svelte'));
 const AesView = lazy(() => import('$lib/components/general/Aes.svelte'));
 const CareDeskView = lazy(() => import('$lib/components/general/CareDesk.svelte'));
 const StoragePageView = lazy(() => import('$lib/components/general/StoragePage.svelte'));
 const CadDesignerView = lazy(() => import('$lib/components/general/CadDesigner.svelte'));
 const DiesPageView = lazy(() => import('$lib/components/general/DiesPage.svelte'));
 const TouchPageView = lazy(() => import('$lib/components/commodities/TouchPage.svelte'));
 const PdfMakerView = lazy(() => import('$lib/components/general/PdfMaker.svelte'));
 const LinksPageView = lazy(() => import('$lib/components/general/LinksPage.svelte'));
 const ScannerView = lazy(() => import('$lib/components/general/Scanner.svelte'));
 const MarginerPageView = lazy(() => import('$lib/components/general/MarginerPage.svelte'));
 const ProcessesPageView = lazy(() => import('$lib/components/general/ProcessesPage.svelte'));
 const ProcessPageView = lazy(() => import('$lib/components/general/ProcessPage.svelte'));
 const MeltingPageView = lazy(() => import('$lib/components/commodities/MeltingPage.svelte'));
 const AppsPageView = lazy(() => import('$lib/components/general/AppsPage.svelte'));
 const RemindersPageView = lazy(() => import('$lib/components/general/RemindersPage.svelte'));
 const PlannerPageView = lazy(() => import('$lib/components/general/PlannerPage.svelte'));
 const ContactsPageView = lazy(() => import('$lib/components/general/ContactsPage.svelte'));
 const RetailPageView = lazy(() => import('$lib/components/general/RetailPage.svelte'));
 const StatisticsPageView = lazy(() => import('$lib/components/general/StatisticsPage.svelte'));
 const ChangelogPageView = lazy(() => import('$lib/components/general/ChangelogPage.svelte'));
 const LabelApisView = lazy(() => import('$lib/components/general/LabelApis.svelte'));
 const ReportProblemView = lazy(() => import('$lib/components/general/ReportProblem.svelte'));
 const SiteView = lazy(() => import('$lib/components/site/Site.svelte'));
 const SitePlansView = lazy(() => import('$lib/components/site/Plans.svelte'));
 const SiteDownloadsView = lazy(() => import('$lib/components/site/Downloads.svelte'));
 const SiteLegalView = lazy(() => import('$lib/components/site/Legal.svelte'));
 const LiveRatesView = lazy(() => import('$lib/components/site/LiveRates.svelte'));
 // The code each page is drawn by, so that a page can be made ready ahead (ahead.ts) and its outline stands until the code is here.
 const pageCodes:Partial<Record<View['page'],PageCode>>={overview:DashboardView,form:RecordFormView,detail:RecordDetailView,'generate-code':ProductLabelsView,contacts:ContactsPageView,aes:AesView,care:CareDeskView,storage:StoragePageView,cad:CadDesignerView,dies:DiesPageView,purity:TouchPageView,'pdf-maker':PdfMakerView,links:LinksPageView,ai:StatisticsPageView,liverates:LiveRatesView,scanner:ScannerView,marginer:MarginerPageView,processes:ProcessesPageView,process:ProcessPageView,melting:MeltingPageView,apps:AppsPageView,planner:PlannerPageView,reminders:RemindersPageView,team:TeamView,activity:ActivityLogView,settings:SettingsPageView,apis:LabelApisView,changelog:ChangelogPageView};
 const codeOf=(v:View):PageCode|undefined=>v.page==='list'?v.kind==='retail'?RetailPageView:RecordsView:v.page==='site'?v.site==='plans'?SitePlansView:v.site==='downloads'?SiteDownloadsView:SiteLegalView:pageCodes[v.page];
 const store=new WorkspaceStore();
 let ready=$state(!hasSessionHint()&&!isWorkspacePath(route.path));let busy=$state(false);
 let startError=$state('');
 function start(){startError='';if(hasSessionHint()||isWorkspacePath(route.path))ready=false;store.init().catch(e=>startError=(e as Error).message).finally(()=>ready=true)}
 // Someone at the sign-in page is about to need the workspace's frame and Overview: they load while the password is typed.
 $effect(()=>{if(!ready||store.user||!authMode)return;const t=setTimeout(()=>{void SidebarView.preload();void NoticesView.preload();void DashboardView.preload()},400);return()=>clearTimeout(t)});
 // The viewer stays once it was used, so a photo has time to go back into its thumbnail.
 let viewEver=$state(false);$effect(()=>{if(imageView.current)viewEver=true});
 $effect(()=>softPhotos());
 // The page's outline (boot.ts) stands until the workspace, or the page to sign in, is drawn in its place.
 $effect(()=>{if(ready&&(!store.user||SidebarView.current&&(codeReady||code?.failed)))void tick().then(bootDone)});
 let menu=$state(false);let collapsed=$state(false);
 // The account menu at the top right; it closes on a press outside (see outside.ts), so a tap on its items works on iPads too.
 let account=$state<HTMLDetailsElement>();
 // Phones: toasts drop from the top, clear of the tab bar and the thumb.
 const phone=new MediaQuery('(max-width: 639.98px)');
 try{collapsed=localStorage.getItem('annexprime-sidebar')==='collapsed'}catch{/* no storage */}
 let statementOpen=$state(false);let searchOpen=$state(false);let keysOpen=$state(false);let ratesOpen=$state(false);let affectedPopup=$state<AffectedInvoice[]|null>(null);let affectedBlocked=$state(false);
 let searchEver=$state(false);let ratesEver=$state(false);let reportEver=$state(false);
 $effect(()=>{if(searchOpen)searchEver=true});
 // Global search opens at once (v2.13): its code comes, and it stands closed on the page, as soon as the workspace has a moment free, so
 // the first press neither downloads nor builds it.
 $effect(()=>{if(!ready||!store.user||untrack(()=>searchEver))return;const on=()=>{searchEver=true};
  if('requestIdleCallback' in window){const id=requestIdleCallback(on,{timeout:2500});return()=>cancelIdleCallback(id)}
  const t=setTimeout(on,900);return()=>clearTimeout(t)});
 $effect(()=>{if(ratesOpen)ratesEver=true});
 // Companies: an owner's account runs up to 5, each with its own GSTIN and books. Settings → Companies registers another; the sidebar switches.
 async function chooseFirm(id:string){if(id===store.company.id)return;try{await store.switchFirm(id)}catch(e){toast.error((e as Error).message)}}
 // Every address and what it shows is in routes.ts: the public site, signing in, and the workspace's pages.
 let view=$derived<View>(viewOf(route.path));
 // Predictions are a part of the Statistics page: old links and bookmarks land there.
 $effect(()=>{if(view.page==='predictions')go('/ai',true)});
 // An alias, an old address or a stray slash is put right in the address bar first, so each page has one address.
 $effect(()=>{const to=canonical(route.path);if(to)go(to+location.search+location.hash,true)});
 // The lists a page works from in memory: store.need loads each once (then it stays current), and the page shows Loading
 // until they are in. v2.09: each page names the lists it reads; any other asks the server for what it shows and needs none.
 const making:Kind[]=['products','works','customers','employees'];
 const pageLists:Partial<Record<View['page'],Kind[]>>={aes:['customers','products','invoices','payments','orders'],reminders:['customers','employees'],scanner:['products','racks'],'generate-code':['products','racks'],
  marginer:['products','employees','works'],processes:making,process:making,'pdf-maker':['products'],dies:['products']};
 // These open at once and load their lists behind the open page: what a list gives (a name, what a picker offers) comes a moment later.
 const opensFirst=new Set<View['page']>(['form','reminders','dies']);
 // What a form picks from. The bills before a new one are no part of it: their rates, buyers and unpaid bills are asked
 // for by themselves (store.hints, retailBuyers, unpaidOf).
 // No form waits for these: its pickers say that they are loading, and what is saved by them waits for them (RecordForm, listsIn). The
 // customers, products and racks of a bill, an order, an estimate, a payment and a rack the form reads by itself (BillLists): a short
 // list whole, from a long one only what it uses. So do the products of a work, and what it needs of the works before it the server works
 // out (WorkForm). A form not named here picks from no list.
 const formKinds:Partial<Record<Kind,Kind[]>>={invoices:['employees'],estimates:['employees'],retail:['employees'],works:['employees'],wages:['employees']};
 const kindOf=(v:View)=>('kind' in v?v.kind:undefined) as Kind|undefined;
 let pageKinds=$derived.by<Kind[]>(()=>{const k=kindOf(view);
  if(view.page==='form'&&k)return formKinds[k]??[];
  // The list of links is the server's own; changing one goes through the products.
  if(view.page==='links')return route.query.has('link')?['products']:[];
  return pageLists[view.page]??[]});
 // v1.69: a record's page reads the record and what it shows besides it from the server (/related, store.openPage), asked again
 // after every catch-up. A form asks for the record it changes, or the invoice it takes a payment for, the same way, unless the
 // record's whole list is in memory. It waits for that answer also with a copy in memory from a page opened earlier: somebody may have
 // changed the record since, and saving the old copy would undo that. Opened from the record's own page it has the answer already.
 const bundleOf=(v:View)=>{const k=kindOf(v);if(!store.user||!k||!('kind' in v)||v.page==='list')return '';
  if(v.page==='form'&&v.invoice)return `invoices/${v.invoice}`;
  // A payment's form names the bill it is on, which comes with the payment alone.
  if(!('id' in v)||!v.id||v.page!=='detail'&&k!=='payments'&&store.loadedKinds.includes(k))return '';
  return `${k}/${v.id}`};
 let bundleKey=$derived(bundleOf(view));
 let bundleDone=$state('');
 // The first load brings nothing the page's own request does not, so only the catch-ups after it ask again.
 let caughtUp=$derived(Math.max(1,store.refreshed));
 $effect(()=>{const key=bundleKey;void caughtUp;untrack(()=>void store.openPage(key).then(()=>{bundleDone=key}).catch(e=>{bundleDone=key;if((e as {status?:number}).status!==404)toast.error((e as Error).message)}))});
 // Not from the sign-in page: signing in lands on the overview, which needs no list.
 // A page that opens first stands there with its pickers saying that they load, so a list that did not come is asked for twice more by
 // itself before the page says so. A refusal (no longer signed in, not allowed) is said at once.
 $effect(()=>{const k=pageKinds;if(!store.user||route.path.startsWith('/login'))return;
  let tries=3,gone=false,later:ReturnType<typeof setTimeout>|undefined;
  const ask=()=>void store.need(k).catch((e:Error&{status?:number})=>{if(gone)return;if(--tries&&!(e.status&&e.status<500))later=setTimeout(ask,3000);else toast.error(e.message)});
  untrack(ask);return()=>{gone=true;clearTimeout(later)}});
 // The code of the page on screen, and whether it came. A page whose code is on its way shows its outline, never nothing.
 let code=$derived(codeOf(view));let codeReady=$derived(!code||!!code.current);
 // A browser that failed to get a page's code once does not ask for it again until AnnexOne is loaded anew (tried in Chromium), so a line
 // that dropped for a moment, or an update of AnnexOne, would leave that page shut. Opening such a page therefore loads it anew by
 // itself: when the line is there, and at most once a minute. Nothing typed is lost, as the page before was left already, and a file being
 // sent makes the browser ask first. Only when that did not help does the page say so (shut).
 let shut=$state(false);
 $effect(()=>{const c=code;if(!c?.failed||codeReady){shut=false;return}
  const anew=()=>{let last=0;try{last=Number(sessionStorage.getItem('annex_anew')??0)}catch{/* no storage: once more is asked by hand */last=Date.now()}
   if(!navigator.onLine||Date.now()-last<60_000){shut=true;return}
   sessionStorage.setItem('annex_anew',String(Date.now()));location.reload()};
  void c.preload().then(got=>{if(!got&&code===c)anew()});addEventListener('online',anew);return()=>removeEventListener('online',anew)});
 let pageReady=$derived(codeReady&&(opensFirst.has(view.page)||store.has(pageKinds))&&(view.page!=='form'||!bundleKey||bundleDone===bundleKey));
 // Another page comes up from a little below, its parts one after another, so it does not snap into place: the parts that are there when
 // it opens, and no others, so what its own requests bring later stands at once. A form, and a page that was waited for behind its grey
 // outline, only fade in (soft): they are wanted now. Nothing moves for whoever asked for less motion.
 let pageEl=$state<HTMLElement>();
 let shownPath=route.path;const easing='cubic-bezier(0.16, 1, 0.3, 1)';
 function arrive(soft:boolean){const el=pageEl;if(!el||route.back||calm())return;
  if(soft||view.page==='form'){el.animate([{opacity:soft?0.4:0},{opacity:1}],{duration:180,easing});return}
  // A page of one block is taken apart into its own parts. What has a rise of its own (the class) is left to that.
  const one=el.children.length===1?el.children[0]:undefined;
  [...(one??el).children].filter(x=>!x.matches('.rise,:has(> .rise)')).slice(0,12).forEach((x,i)=>x.animate([{opacity:0,translate:'0 0.6rem'},{opacity:1,translate:'none'}],{duration:360,delay:Math.min(i,4)*28,easing,fill:'backwards'}))}
 // A page come back to stands there at once, as it was left (still).
 let still=$state(route.back);
 $effect(()=>{const path=route.path;if(path===shownPath)return;shownPath=path;untrack(()=>{still=route.back;if(drawn)arrive(false)})});
 let record=$derived('id' in view&&view.id?store.records.find(x=>x.id===view.id&&x.kind===view.kind):undefined);
 // Whether the page itself is on screen, or its grey outline while its code, its lists or its record are on their way.
 let drawn=$derived(pageReady&&!((view.page==='detail'||view.page==='generate-code')&&!record&&(!store.recordsLoaded||bundleDone!==bundleKey)));
 let waited=false;
 $effect(()=>{if(!drawn)waited=true;else if(waited){waited=false;untrack(()=>arrive(true))}});
 // Pages made ready before they are opened (ahead.ts): the code of the ones used most, while nobody waits for anything, and the page of a
 // link that is about to be pressed, with its record or the first rows of its list.
 $effect(()=>{if(!store.user||!store.recordsLoaded||sparing())return;return whenFree([RecordsView,RecordDetailView,RecordFormView,CustomerStatementView].map(x=>()=>x.preload()),900)});
 $effect(()=>{if(!store.user)return;return watchLinks(url=>{const v=viewOf(url.pathname),role=store.user?.role??'';void codeOf(v)?.preload();
  if(!('kind' in v)||!canRead(role,v.kind)||!hasFeature(kindFeatures[v.kind]??''))return;
  // A record's page, and a form that changes one, both open with that record.
  const key=bundleOf(v);if(key)store.readyPage(key);
  // A list with something in its address (a tab, a date) opens as that says, which only the page itself knows.
  else if(v.page==='list'&&!url.search)listAhead(v.kind,store.metal,`${store.company.id}/${store.user?.id??''}`,store.view)})});
 // The list a record's page goes back to: Retail invoices (/retail) are a table of their own.
 let listHome=$derived('kind' in view?{label:kindLabels[view.kind].many,href:`/${kindPath(view.kind)}`}:{label:'',href:'/'});
 // Opening a gold or silver record (from search, a link or a scan) switches the app to its metal.
 $effect(()=>{const r=record,ms=r?metalsOfRecord(r):[];if(ms.length&&!ms.includes(untrack(()=>store.metal)))store.setMetal(ms[0])});
 // Switching metal on a record of the other metal goes to that module's list.
 function chooseMetal(m:Metal){store.setMetal(m);const ms=record?metalsOfRecord(record):[];if(record&&ms.length&&!ms.includes(m))go(`/${kindPath(record.kind)}`)}
 let user=$derived(store.user);
 // An imitation metal (General, Brass) has no fine, so no metal stock: the page and its shortcut go while the app is in one.
 $effect(()=>{gates.metalStock=!isImitation(store.settings,store.metal)});
 $effect(()=>{gates.industry=store.user?industryOf(store.company).key:''});
 // Metal stock asked for in a metal without it, or the Plans page while root keeps it hidden.
 let gatedPage=$derived(('kind' in view&&view.kind==='commodities'&&!gates.metalStock)?`${store.metal} has no metal stock`:view.page==='site'&&view.site==='plans'&&gates.loaded&&!gates.plans?'Plans are not open yet':'');
 // The feature this page needs that the account's plan leaves out (root console → Plans), '' when it opens; the API refuses it anyway.
 let planLocked=$derived.by(()=>{const v=view;const f='kind' in v?kindFeatures[v.kind]??'':v.page==='process'?'processes':pageFeatures['/'+v.page]??'';return hasFeature(f)?'':f});
 // A page the person's role does not open (roles.ts) says so; the API refuses what it reads anyway. Home is the first page
 // it does open, for a custom role without the overview.
 let roleClosed=$derived.by(()=>{const v=view;if(!user||v.page==='site'||v.page==='missing')return false;return !pageOpensFor(user.role,'kind' in v?`/${kindPath(v.kind)}`:v.page==='overview'?'/':v.page==='process'?'/processes':`/${v.page}`)});
 $effect(()=>{if(user&&view.page==='overview'&&roleClosed)go(firstPage(user),true)});
 // A suspended account (root console) opens Customer care alone, to report a problem; every other page says why.
 let reporting=$state(false);
 $effect(()=>{if(reporting)reportEver=true});
 let isAdmin=$derived(!!user&&['owner','admin'].includes(user.role));
 // Signed out: the site's pages (/, /plans, /downloads, /privacy, /terms), the sign-in pages, and for a workspace page the
 // sign-in page first (it comes back after); any other address is the site's "not found", not a sign-in.
 let sitePage=$derived(sitePages[route.path]);
 let authMode=$derived(authPages[route.path]);
 $effect(()=>{if(!ready||startError)return;const here=route.path+location.search;
  if(!user&&route.path!=='/'&&isWorkspacePath(route.path))go(`/login?next=${encodeURIComponent(here)}`,true);
  else if(user&&authMode)go(nextPath(route.query.get('next')),true)});
 let crumbs=$derived.by(()=>{const c:{label:string;href?:string}[]=[];if(view.page==='overview')return [{label:'Overview'}];if(view.page==='missing')return [{label:'Not found'}];if(view.page==='site')return [{label:siteTitles[view.site]}];
  if(view.page==='process'){const id=view.product;return [{label:'Processes',href:'/processes'},{label:store.records.find(x=>x.kind==='products'&&x.id===id)?.name??'Process'}]}
  if('kind' in view){const k=kindLabels[view.kind];c.push(listHome);if(view.page==='form')c.push({label:view.id?`Edit ${record?.code||k.one.toLowerCase()}`:`New ${k.one.toLowerCase()}`});if(view.page==='detail')c.push({label:record?.name&&!['invoices','retail','estimates','payments','orders'].includes(view.kind)?record.name:record?.code||'Record'});if(view.page==='generate-code')c.push({label:record?.name||record?.code||'Product',href:`/products/${view.id}`},{label:'Generate Barcode'});return c}
  return [{label:pageTitles[view.page]}]});
 let title=$derived(crumbs.at(-1)!.label);
 $effect(()=>{document.title=`${user?title:authMode?authTitles[authMode]:sitePage?siteTitles[sitePage]:'Not found'} · AnnexOne`});
 // ?print=1 (the Print action in lists) prints the record once its page has drawn; documents print as their PDF.
 $effect(()=>{const r=record;if(view.page==='detail'&&r&&bundleDone===bundleKey&&route.query.get('print')){go(route.path,true);if(printsPDF(r))void import('$lib/pdf').then(p=>p.printRecordPDF(r,store.company,store.near,store.metal)).catch(e=>toast.error((e as Error).message));else void tick().then(()=>setTimeout(print,300))}});
 // A little after signing in, the PDF code and its fonts load in the background, so the first PDF or print does not wait for them.
 $effect(()=>{if(!user)return;const t=setTimeout(()=>{void import('$lib/pdf').then(p=>p.warmPDF()).catch(()=>{/* the first PDF loads it instead */})},2500);return()=>clearTimeout(t)});
 onMount(()=>{
  onSignedOut(()=>{if(store.user)void store.sessionLost().then(kept=>{if(!kept&&store.user){store.signedOut();toast.error('Your session ended. Please sign in again.')}})});
  start();
  void loadSiteFlags();
  // Back to a tab showing the sign-in page: another tab may have signed in meanwhile.
  const back=()=>{if(document.visibilityState==='visible'&&ready&&!startError)void store.resume()};
  document.addEventListener('visibilitychange',back);
  const key=(e:KeyboardEvent)=>{
   // In AnnexOne Desktop, Ctrl+, opens the app's own Settings window, signed in here or not.
   if(desktop&&e.ctrlKey&&!e.altKey&&e.key===','){e.preventDefault();desktop.settings();return}
   if(!store.user)return;
   if((e.metaKey||e.ctrlKey)&&e.key==='k'){e.preventDefault();searchOpen=true;return}
   // The print shortcuts this computer chose (Settings → Printing): Direct print (or Alt+Shift+I) sends the page's document
   // straight to its printer; Print opens its print window. A page that prints takes the event; on a page with nothing to
   // print, Ctrl+P is the browser's own print of the screen and any other key says so.
   const name=keyName(e);
   if(name&&(name===printKeys.direct||name==='Alt+Shift+I')){
    e.preventDefault();const ev=new CustomEvent('annex:instant-print',{cancelable:true});window.dispatchEvent(ev);if(!ev.defaultPrevented)toast.info('Open a printable record, statement, or barcode page to use Instant Print.');return}
   if(name&&name===printKeys.print){const ev=new CustomEvent('annex:print',{cancelable:true});window.dispatchEvent(ev);if(ev.defaultPrevented||name!=='Ctrl+P'){e.preventDefault();if(!ev.defaultPrevented)toast.info('Open a printable record, statement, or barcode page to print.')}return}
   const typing=(e.target as HTMLElement).closest?.('input,textarea,select,[contenteditable]');
   if(!typing&&!e.altKey&&!e.ctrlKey&&!e.metaKey){
    if(e.key==='Escape'&&!e.defaultPrevented&&!searchOpen&&!keysOpen&&!ratesOpen&&!statementOpen&&!menu&&!document.querySelector('[role="dialog"],[role="alertdialog"],[data-bits-floating-content-wrapper]')&&canGoBack()){e.preventDefault();goBack('/')}
    // A form lists its own shortcuts (RecordForm's data-page-keys); elsewhere the app's list opens.
    else if(e.key==='?'){if(document.querySelector('[data-page-keys]'))return;e.preventDefault();keysOpen=true}
    else if(e.key==='/'){const box=document.querySelector<HTMLInputElement>('main input[aria-label^="Search"]');if(box){e.preventDefault();box.focus()}}
    return;
   }
   if(!e.altKey||e.ctrlKey||e.metaKey)return;
   // Alt+R on any page, typing or not: live rates (MCX Futures and live bullion feeds), only for users with live rate
   // permission (root user always has access). Payments and metal stock switch their direction with Alt+Shift+R instead.
   if(e.code==='KeyR'&&!e.shiftKey){if(!canLiveRate(store.user))return;e.preventDefault();ratesOpen=!ratesOpen;return}
   // Alt+Shift+G and Alt+Shift+S: the MCX Gold or Silver rate into the field being typed in, a gram or a kilogram as the
   // metal's weight unit is set (fillMcxRate). Save PDF keeps Ctrl+Shift+S.
   if(e.shiftKey&&(e.code==='KeyG'||e.code==='KeyS')){if(!canLiveRate(store.user))return;e.preventDefault();e.stopImmediatePropagation();const m=e.code==='KeyG'?'Gold':'Silver',u=unitOf(settingsOf(store.company),m);
    void import('$lib/mcx').then(({fillMcxRate})=>fillMcxRate(m,u,e.target)).then(r=>toast.success(`MCX ${m.toLowerCase()} ₹${Number(r.value).toLocaleString('en-IN',{minimumFractionDigits:2})} / ${u}${r.put?' put in the field':''} · expiry ${dateLabel(r.expiry)}`,{duration:r.put?1800:5000})).catch(err=>toast.error((err as Error).message));return}
   // Alt+N: a new record of this module; Alt+I, P, O, M: invoices, payments, orders, metal stock.
   const to=({KeyI:'/invoices',KeyP:'/payments',KeyO:'/orders',KeyM:gates.metalStock?'/metal-stock':''} as Record<string,string>)[e.code];
   const fresh='kind' in view&&canWrite(store.user.role,view.kind)?view.kind:newKind;
   if(to){e.preventDefault();go(to)}else if(e.code==='KeyN'&&fresh){e.preventDefault();go(`/${kindPath(fresh)}/new`)}
  };
  // Nothing reloads on focus, on the tab coming into view or on a hover over the tab (a browser's tab preview shows the page without
  // a click): live updates keep the lists current, and a dropped stream reloads once when it comes back. The page of a link the
  // pointer rests on is another matter (watchLinks above).
  addEventListener('keydown',key);
  return()=>{removeEventListener('keydown',key);document.removeEventListener('visibilitychange',back)};
 });
 // A form lists customers, products and racks: it opens on fresh ones, never on any deleted elsewhere.
 $effect(()=>{if(view.page==='form')untrack(()=>store.sync())});
 // Settings has a menu of its own, so the app's sidebar narrows to icons there (unless opened by hand on that page); the choice
 // made elsewhere is kept as it was.
 let wideOnSettings=$state(false);
 let narrowSide=$derived(collapsed||(view.page==='settings'&&!wideOnSettings));
 $effect(()=>{if(view.page!=='settings')wideOnSettings=false});
 const keepSide=()=>{try{localStorage.setItem('annexprime-sidebar',collapsed?'collapsed':'open')}catch{/* no storage */}};
 function toggleSidebar(){if(view.page==='settings'){if(narrowSide){wideOnSettings=true;if(collapsed){collapsed=false;keepSide()}}else wideOnSettings=false;return}collapsed=!collapsed;keepSide()}
 // Runs an API call, shows its message, and returns whether it worked.
 async function run(call:()=>Promise<Reply|unknown>,fallback='Saved',action?:(r:Reply|unknown)=>{label:string;onClick:()=>void}|undefined){busy=true;try{const r=await call();toast.success((r as Reply)?.message||fallback,{action:action?.(r)});return true}catch(e){toast.error((e as Error).message);throw e}finally{busy=false}}
 // after: Save & Print, Save & Instant Print or Save & PDF on an invoice or payment, done once it is saved.
 async function save(r:ERPRecord|ERPRecord[],after?:AfterSave){if(view.page!=='form')return undefined;const {kind}=view;const editing=!!view.id;let saved=undefined as ERPRecord|undefined;
  // A saved invoice or retail bill that hands goods over offers its delivery slip (Settings → Printing → Delivery slip).
  const slip=()=>{const done=saved;if(!done||after==='slip'||!hasDeliverySlip(done))return undefined;return {label:'Delivery slip',onClick:()=>void import('$lib/rowmenu').then(({deliveryRow})=>deliveryRow(done,{company:store.company,papers:r=>store.papers(r),metal:store.metal,writable:true}))}};
  await run(async()=>{if(Array.isArray(r))return store.createMany(kind,r);const reply=await (editing?store.update(r):store.create(kind,r)).catch(e=>{const list=(e as {affectedInvoices?:AffectedInvoice[]}).affectedInvoices;if(list?.length){affectedPopup=list;affectedBlocked=true}throw e});saved=reply.data;if(reply.affectedInvoices?.length){affectedPopup=reply.affectedInvoices;affectedBlocked=false}return reply},'Saved',slip);
  // The success animation plays over the page while it moves on (run threw, and this never ran, if the save failed).
  celebrate(editing?'Saved':'Created');
  // A retail bill goes straight on to taking its payment; work added from an employee's page goes back there.
  // The form leaves the browser's history with it: Back from the page after it goes to where the form was opened, never into a saved form.
  leave(saved?.type==='retail'?`/${kindPath(kind)}/${saved.id}?pay=1`:editing?`/${kindPath(kind)}/${view.id}`:route.query.has('employee')?`/employees/${saved?.customerId}`:`/${kindPath(kind)}`);
  const done=saved;if(done&&after)void import('$lib/rowmenu').then(({afterSave})=>afterSave(done,{company:store.company,papers:r=>store.papers(r),metal:store.metal,writable:true},after));return done}
 async function action(name:'issue'|'convert'|'stock'|'finish'|'shift'|'status'|'archive',payload?:unknown,target?:ERPRecord){const r=target||record;if(!r)return;
  const reply=await store.action(r,name,payload).catch(e=>{toast.error((e as Error).message);throw e});toast.success(reply.message);
  if(name==='issue'||name==='convert')celebrate(name==='issue'?'Issued':'Converted');
  if(name==='archive'&&!target)leaveGone(r.id,`/${kindPath(r.kind)}`);if(name==='convert'){const inv=reply.data as ERPRecord|undefined;go(inv?.id?`/invoices/${inv.id}`:'/invoices')}}
 async function logout(){try{await store.logout();toast.success('Logged out')}catch(e){toast.error(`You are still signed in on this device. ${(e as Error).message}`);return}go('/login',true)}
 let username=$state('');let usernameError=$state('');
 async function saveUsername(e:SubmitEvent){e.preventDefault();usernameError='';busy=true;try{toast.success((await store.updateAccount(username.trim().toLowerCase())).message)}catch(err){usernameError=(err as Error).message}finally{busy=false}}
 $effect(()=>{if(!canLiveRate(user))ratesOpen=false});
 let shortcuts=$derived<[string,[string,string][]][]>([
  ['Anywhere',[['Ctrl+K','Search'],...(desktop?[['Ctrl+,','Desktop settings (this computer)'] as [string,string]]:[]),[printKeys.print,'Print (any printable page)'],[`${printKeys.direct} Alt+Shift+I`,'Direct print (Instant Print, any printable page)'],['Esc','Go back'],...(canLiveRate(user)?[['Alt+R','Live rates (MCX and bullion feeds)'] as [string,string],['Alt+Shift+G','MCX Gold rate into the field (a g or kg)'] as [string,string],['Alt+Shift+S','MCX Silver rate into the field (a g or kg)'] as [string,string]]:[]),['Alt+N','New record of this module'],['Alt+I','Invoices'],['Alt+P','Payments'],['Alt+O','Orders'],...(gates.metalStock?[['Alt+M','Metal stock'] as [string,string]]:[]),['/','Search this list'],['?','These shortcuts']]],
  ['Invoices, orders and estimates',[['F2','Product search'],['F4','Customer or supplier'],['Alt+F','See customer fine & previous fine changes'],['F9 / Alt+W','Scale weight directly'],[printKeys.print,'Print'],[printKeys.direct,'Direct print'],['Ctrl+Shift+S','Save PDF'],['Enter','Add the line (in weight, purity, wastage or rate)'],['Alt+L','Add the line'],['Alt+C','Retail: price at purity + wastage into the fine rate'],['F8','Scan with phone'],['Alt+S Ctrl+Enter','Save']]],
  ['Payments',[['F4','Customer or vendor'],['Alt+F','See party fine & previous fine changes'],[printKeys.print,'Print'],[printKeys.direct,'Direct print'],['Ctrl+Shift+S','Save PDF'],['Alt+1','Cash row'],['Alt+2','Fine row'],['Alt+3','Fine cut row'],['Alt+Shift+R','Received or paid'],['Alt+S','Record payment']]],
  ['Metal stock',[['Alt+Shift+R','Add or remove'],['Alt+S','Save']]],
 ]);
 let decisionBusy=$state(false);
 // The sign-in request on screen stays the one it is until it is answered or gone: another arriving first in the list must not
 // take its place under a click meant for this one.
 let askedId=$state('');
 let asked=$derived(store.privacyRequests.find(x=>x.id===askedId)??store.privacyRequests[0]);
 $effect(()=>{const id=asked?.id??'';if(id!==askedId)untrack(()=>askedId=id)});
 // The bills a purchase changed belong to the person who saved it: they go when that person signs out.
 $effect(()=>{if(!store.user)untrack(()=>affectedPopup=null)});
 async function decideLogin(id:string,decision:'accept'|'block'){decisionBusy=true;try{const r=await store.decidePrivacyRequest(id,decision);toast.success(r.message)}catch(e){toast.error((e as Error).message)}finally{decisionBusy=false}}
 let newKind=$derived(view.page==='list'&&user&&canWrite(user.role,view.kind)?view.kind:view.page==='overview'&&user&&canWrite(user.role,'invoices')?'invoices' as Kind:undefined);
</script>

<Toaster position={phone.current?'top-center':'bottom-right'} closeButton/><PreparingPDF/>
<!-- The success animation after a save (celebrate in lib/success.svelte.ts). -->
{#if success.n>0&&SuccessBurstView.current}{const C=$derived(SuccessBurstView.current)}<C/>{/if}
{#snippet notLoaded()}<div class="mx-auto grid max-w-xl justify-items-center gap-3 py-16 text-center"><p class="text-xl font-semibold">This page could not load</p><p class="label">AnnexOne was updated, or the connection dropped. Reload to open it.</p><Button onclick={()=>location.reload()}>Reload</Button></div>{/snippet}
<!-- A statement's Instant Print asks its page here first (askPrintOptions). -->
{#if printAsk.current&&PrintOptionsView.current}{const C=$derived(PrintOptionsView.current)}<C/>{/if}
<!-- A product's photos full screen, from any thumbnail (viewImages). -->
{#if viewEver&&ImageViewerView.current}{const C=$derived(ImageViewerView.current)}<C/>{/if}
{#if !ready}<div class="grid min-h-dvh place-items-center"><div class="flex items-center gap-2.5" role="status"><img src="/brand.svg" alt="" class="size-7 animate-pulse"/><span class="label">Loading AnnexOne…</span></div></div>
{:else if !user&&startError&&!authMode&&!sitePage}<div class="grid min-h-dvh place-items-center p-4"><div class="grid max-w-sm justify-items-center gap-3 text-center"><img src="/brand.svg" alt="" class="size-7"/><p class="font-medium">AnnexOne could not open</p><p class="label">{startError}</p><div class="flex gap-2"><Button onclick={start}>Try again</Button><Button variant="outline" href="/login">Sign in</Button></div></div></div>
{:else if !user}
 {#if authMode}{const C=$derived(AuthPageView.current)}{#if C}<C mode={authMode} authenticate={async auth=>{startError='';await store.authenticate(auth);toast.success(auth.message||`Signed in to ${auth.company.name}`)}}/>{/if}
 {:else if sitePage}{const C=$derived(SiteView.current)}{#if C}<C page={sitePage}/>{/if}
 {:else if !isWorkspacePath(route.path)}{const C=$derived(SiteView.current)}{#if C}<C page="missing"/>{/if}{/if}
{:else}
{#if SidebarView.current}{const C=$derived(SidebarView.current)}<C {user} company={store.company} firms={store.firms} choose={chooseFirm} collapsed={narrowSide} open={menu} close={()=>menu=false} {logout}/>{/if}
<!-- Phones and tablets (below lg): the sidebar is a drawer, a tab bar sits at the bottom and lists add with a round button. -->
<div class={['flex min-h-dvh flex-col transition-[padding] duration-300 ease-(--ease-sheet)',narrowSide?'lg:pl-16':'lg:pl-64']}>
 <header class="top-bar no-print sticky top-0 z-20 flex h-(--header-h) items-center gap-1.5 border-b bg-white/80 px-2 pt-(--safe-top) backdrop-blur-xl backdrop-saturate-150 sm:gap-2 sm:px-4 lg:px-6">
  <Button variant="ghost" size="icon" class="lg:hidden" aria-label="Open menu" onclick={()=>menu=true}><Menu/></Button>
  <Button variant="ghost" size="icon" class="hidden lg:inline-flex" aria-label={narrowSide?'Expand sidebar':'Collapse sidebar'} onclick={toggleSidebar}><PanelLeft/></Button>
  {#if canGoBack()}<Button variant="ghost" size="icon-sm" aria-label="Back to previous page" title="Back" onclick={()=>goBack('/')}><ArrowLeft/></Button>{/if}
  <nav aria-label="Breadcrumb" class="min-w-0"><ol class="flex min-w-0 items-center gap-1">{#each crumbs as c,i}<li class={['flex min-w-0 items-center gap-1',i<crumbs.length-1&&'hidden sm:flex']}>{#if i>0}<ChevronRight class="text-muted-foreground size-4 shrink-0"/>{/if}{#if c.href&&i<crumbs.length-1}<a href={c.href} class="label truncate text-sm hover:text-black">{c.label}</a>{:else}<h1 class="truncate text-base font-semibold">{c.label}</h1>{/if}</li>{/each}</ol></nav>
  <div class="ml-auto flex items-center gap-2">
   <!-- A company that works in one metal (Settings) has no switch, only its metal. -->
   {#if store.settings.oneMetal}<span class="flex shrink-0 items-center gap-1.5 rounded-lg bg-accent px-3 py-1.5 text-xs font-semibold sm:text-sm" title={`This business works in ${store.metal.toLowerCase()} (Settings)`}><span class={['metal-dot',store.metal.toLowerCase()]}></span>{store.metal}</span>
   <!-- Up to three metals fit as buttons; more (imitation metals added in Settings) go in a list. -->
   {:else if store.settings.metals.length>3}<div class="flex shrink-0 items-center gap-1.5"><span class={['metal-dot',store.metal.toLowerCase()]}></span><NativeSelect size="sm" class="font-semibold" aria-label="Commodity" value={store.metal} onchange={e=>chooseMetal(e.currentTarget.value)}>{#each store.settings.metals as m (m.name)}<option value={m.name}>{m.name}{m.type==='imitation'?' · imitation':''}</option>{/each}</NativeSelect></div>
   {:else}<ToggleGroup.Root type="single" variant="outline" size="sm" value={store.metal} onValueChange={v=>{if(v)chooseMetal(v as Metal)}} aria-label="Commodity">{#each store.settings.metals.map(x=>x.name) as m (m)}<ToggleGroup.Item value={m} title={`Work in ${m.toLowerCase()}`} class="px-2 text-xs font-semibold sm:px-2.5 sm:text-sm"><span class={['metal-dot',m.toLowerCase()]}></span><span class="sm:hidden">{m.slice(0,1)}</span><span class="hidden sm:inline">{m}</span></ToggleGroup.Item>{/each}</ToggleGroup.Root>{/if}
   <Button variant="outline" onpointerenter={()=>void GlobalSearchView.preload()} onclick={()=>searchOpen=true} aria-label="Search"><Search data-icon="inline-start"/><span class="hidden sm:inline">Search</span><kbd class="label hidden lg:inline">Ctrl K</kbd></Button>
   {#if newKind}<Button href={`/${kindPath(newKind)}/new`} class="hidden lg:inline-flex"><Plus data-icon="inline-start"/>New {kindLabels[newKind].one.toLowerCase()}</Button>{/if}
   {#if canRead(user.role,'racks')&&RackAlertsView.current}{const C=$derived(RackAlertsView.current)}<C stamp={store.refreshed} company={store.company} metal={store.metal} writable={canWrite(user.role,'racks')} remove={r=>action('archive',undefined,r)}/>{/if}
   {#if NoticesView.current}{const C=$derived(NoticesView.current)}<C {store}/>{/if}
   <details class="relative hidden sm:block" {@attach outside(()=>{if(account)account.open=false})} bind:this={account} onfocusout={closeOnTabOut}>
    <summary class="grid size-9 cursor-pointer list-none place-items-center rounded-full border bg-muted text-xs font-semibold [&::-webkit-details-marker]:hidden" aria-label="Account menu">{user.name.split(/\s+/).map(w=>w[0]).join('').slice(0,2).toUpperCase()}</summary>
    <div class="drop absolute right-0 mt-2 w-64 origin-top-right rounded-md border bg-white p-1.5 shadow-xl">
     <div class="border-b px-2.5 py-2"><div class="truncate font-medium">{user.name}</div><div class="label truncate">{user.email}</div><div class="label capitalize">{roleLabel(user.role)} · {store.company.name}</div>{#if store.access}<div class="label truncate">Plan: {accessLabel(store.access)}</div>{/if}</div>
     <a href="/settings" class="flex items-center gap-2 rounded px-2.5 py-2 hover:bg-accent" onclick={e=>(e.currentTarget.closest('details') as HTMLDetailsElement).open=false}><SettingsIcon class="size-4"/>Settings</a>
     {#if desktop}<a href="/desktop" class="flex items-center gap-2 rounded px-2.5 py-2 hover:bg-accent" onclick={e=>(e.currentTarget.closest('details') as HTMLDetailsElement).open=false}><MonitorCog class="size-4"/>Desktop settings<kbd class="label ml-auto">Ctrl ,</kbd></a>{/if}
     <button class="flex w-full items-center gap-2 rounded px-2.5 py-2 text-left hover:bg-accent" onclick={e=>{(e.currentTarget.closest('details') as HTMLDetailsElement).open=false;keysOpen=true}}><Keyboard class="size-4"/>Keyboard shortcuts<kbd class="label ml-auto">?</kbd></button>
     <button class="flex w-full items-center gap-2 rounded px-2.5 py-2 text-left hover:bg-accent" onclick={logout}><LogOut class="size-4"/>Log out</button>
    </div>
   </details>
  </div>
 </header>
 <!-- Weights draw with the company's decimals; a change in Settings redraws the page. -->
 {#key store.weightFormat}<main bind:this={pageEl} data-still={still||undefined} class={['mx-auto w-full flex-1 p-3 sm:p-4',view.page==='settings'?'md:px-4 md:py-5':'max-w-7xl md:p-6',view.page!=='form'&&(newKind?'max-lg:pb-[calc(var(--tabbar-h)+5.5rem)]':'max-lg:pb-[calc(var(--tabbar-h)+1rem)]')]}>
  {#if store.loadError}<Alert.Root variant="destructive" class="mb-4"><Alert.Title>Could not load the workspace</Alert.Title><Alert.Description><p>{store.loadError}</p><Button size="sm" variant="outline" onclick={()=>store.refresh().catch(()=>{/* the alert shows why */})}>Try again</Button></Alert.Description></Alert.Root>{/if}
  {#if store.access?.suspended&&view.page!=='care'}<div class="mx-auto grid max-w-xl justify-items-center gap-3 py-16 text-center"><p class="text-xl font-semibold">AnnexOne suspended this account</p><p>{store.access.suspended}</p><p class="label">Your data is kept. Report a problem to AnnexOne to sort it out; the answer shows under Customer care → Problems.</p><div class="flex flex-wrap justify-center gap-2"><Button onclick={()=>reporting=true}>Report a problem</Button><Button variant="outline" href="/care?tab=problems">Your reports</Button><Button variant="ghost" onclick={logout}>Log out</Button></div></div>
  {:else if planLocked}<div class="mx-auto grid max-w-xl justify-items-center gap-3 py-16 text-center"><p class="text-xl font-semibold">{featureLabels[planLocked]??planLocked} is not in your plan</p><p class="label">Your account is on {store.access?.plan??'a plan'}, which does not include it. Ask AnnexOne to change your plan; your data is kept.</p><div class="flex flex-wrap justify-center gap-2"><Button href="/">Go to overview</Button><Button variant="outline" href="/care?tab=problems">Ask AnnexOne</Button></div></div>
  {:else if roleClosed}<div class="mx-auto grid max-w-xl justify-items-center gap-3 py-16 text-center"><p class="text-xl font-semibold">Your role does not open this page</p><p class="label">You are {roleLabel(user.role)} at {store.company.name}. Ask the owner or an administrator to change what it opens, under Team.</p><Button href={firstPage(user)}>Go to your page</Button></div>
  {:else if gatedPage}<div class="mx-auto grid max-w-xl justify-items-center gap-3 py-16 text-center"><p class="text-xl font-semibold">{gatedPage}</p><p class="label">{'kind' in view?'Metal stock keeps fine, and an imitation metal such as General has none. Its stock is the products’ own, under Products.':'AnnexOne does not take payments for plans yet. Ask AnnexOne which plan suits your business.'}</p><Button variant="outline" href="/">Go to Overview</Button></div>
  <!-- Plans, downloads and the legal pages open here too, inside the workspace, for someone signed in. -->
  {:else if view.page==='site'}<div class="mx-auto max-w-6xl">{#if view.site==='plans'}{#if SitePlansView.current}{const C=$derived(SitePlansView.current)}<C access={store.access} signedIn/>{/if}{:else if view.site==='downloads'}{#if SiteDownloadsView.current}{const C=$derived(SiteDownloadsView.current)}<C root={!!user.root}/>{/if}{:else}<div class="mx-auto max-w-3xl">{#if SiteLegalView.current}{const C=$derived(SiteLegalView.current)}<C page={view.site}/>{/if}</div>{/if}</div>
  <!-- The code of a page may be gone from the server: AnnexOne was updated while this tab stood open. A reload brings the new one. -->
  {:else if shut&&!codeReady}{@render notLoaded()}
  {:else if !pageReady}<PageSkeleton shape={view.page==='detail'||view.page==='form'?view.page:'list'}/>
  {:else if view.page==='overview'}{#if DashboardView.current}{const C=$derived(DashboardView.current)}<C {store} records={store.view} company={store.company} who={user.id} metal={store.metal} stamp={store.changes.records??0} papers={r=>store.papers(r)} reminders={canRead(user.role,'expenses')&&hasFeature('reminders')?store.reminders:[]} canWrite={k=>canWrite(user.role,k)} liveRate={canLiveRate(user)}/>{/if}
  {:else if view.page==='list'&&view.kind==='retail'}{#if RetailPageView.current}{const C=$derived(RetailPageView.current)}<C {store}/>{/if}
  {:else if view.page==='list'}{#if RecordsView.current}{const C=$derived(RecordsView.current)}{#key view.kind}<C kind={view.kind} records={store.view} company={store.company} metal={store.metal} writable={canWrite(user.role,view.kind)} search={(q:string)=>store.search(q,view.page==='list'?view.kind:undefined)} remove={r=>action('archive',undefined,r)} removeMany={(rows,gone)=>store.removeMany(rows,gone)} bulkEdit={(edit,kind)=>store.bulkEdit(edit,kind)} {store} settleable={canSettle(user.role,view.kind)}/>{/key}{/if}
  {:else if view.page==='form'}
   {const v=$derived(view)}
   {const leaveForm=()=>goBack(v.id?`/${kindPath(v.kind)}/${v.id}`:listHome.href)}
   <div class={['mx-auto grid gap-3',['invoices','retail','estimates','orders','payments'].includes(v.kind)?'max-w-6xl':'max-w-4xl']}>
    <!-- The form's own bar holds the way back; without a form it stands here. -->
    {#if !canWrite(user.role,v.kind)||v.id&&!record||!RecordFormView.current}<Button variant="ghost" size="sm" class="no-print justify-self-start" onclick={leaveForm}><ArrowLeft data-icon="inline-start"/>Back</Button>{/if}
    {#if !canWrite(user.role,v.kind)}<p>Your role does not allow this action.</p>
    {:else if v.id&&!record&&!store.recordsLoaded}<PageSkeleton shape="form"/>
    {:else if v.id&&!record}<p>This record was not found. It may have been deleted.</p>
    {:else if RecordFormView.current}{const C=$derived(RecordFormView.current)}{#key `${v.kind}/${v.id}/${v.invoice}/${store.metal}/${route.query.has('retail')}`}<C kind={v.kind} records={store.near} behind={pageKinds} company={store.company} metal={store.metal} {busy} submit={save} editing={!!record} addImage={(f:File)=>store.addImage(f)} addCustomer={async c=>(await store.create('customers',c)).data} findBusiness={q=>store.findAes(q)} initial={record||(v.invoice?{invoiceId:v.invoice} as ERPRecord:undefined)} {store} goBack={leaveForm}/>{/key}{/if}
   </div>
  {:else if view.page==='detail'}
   {#if record}<div class="mx-auto grid max-w-5xl gap-3"><Button variant="ghost" size="sm" class="no-print justify-self-start" onclick={()=>goBack(listHome.href)}><ArrowLeft data-icon="inline-start"/>Back</Button>
    <section class="rounded-lg border bg-white p-4 md:p-6 print:border-0 print:p-0">{#if RecordDetailView.current}{const C=$derived(RecordDetailView.current)}{#key record.id}<C {record} records={store.near} company={store.company} metal={store.metal} {busy} writable={canWrite(user.role,record.kind)} {action} statement={()=>statementOpen=true} comment={(r,text)=>run(()=>store.comment(r,text))} pay={p=>run(()=>record?.kind==='retail'?store.payRetail(record,p):store.pay(p))} {store} settleable={canSettle(user.role,record.kind)} settle={r=>run(()=>store.settle(r))}/>{/key}{/if}</section></div>
   {:else if !store.recordsLoaded||bundleDone!==bundleKey}<PageSkeleton shape="detail"/>
   {:else}<div class="grid justify-items-center gap-3 py-16 text-center"><p class="font-medium">This record was not found. It may have been deleted.</p><Button variant="outline" href={`/${kindPath(view.kind)}`}>Back to {kindLabels[view.kind].many.toLowerCase()}</Button></div>{/if}
  {:else if view.page==='generate-code'}
   {#if record}<div class="mx-auto grid max-w-5xl gap-3"><Button variant="ghost" size="sm" class="no-print justify-self-start" onclick={()=>goBack(`/products/${record.id}`)}><ArrowLeft data-icon="inline-start"/>Back</Button>
    <section class="rounded-lg border bg-white p-4 md:p-6 print:border-0 print:p-0">{#if ProductLabelsView.current}{const C=$derived(ProductLabelsView.current)}{#key record.id}<C product={record} {store} touchAt={Number(route.query.get('touch'))||0}/>{/key}{/if}</section></div>
   {:else if !store.recordsLoaded||bundleKey&&bundleDone!==bundleKey}<PageSkeleton shape="detail"/>
   {:else}<div class="grid justify-items-center gap-3 py-16 text-center"><p class="font-medium">This product was not found. It may have been deleted.</p><Button variant="outline" href="/products">Back to products</Button></div>{/if}
  {:else if view.page==='contacts'}{#if ContactsPageView.current}{const C=$derived(ContactsPageView.current)}{#key store.company.id}<C {store} writable={canWrite(user.role,'customers')}/>{/key}{/if}
  {:else if view.page==='aes'}{#if AesView.current}{const C=$derived(AesView.current)}<C {store} id={view.bill} writable={canWrite(user.role,'invoices')}/>{/if}
  {:else if view.page==='care'}{#if CareDeskView.current}{const C=$derived(CareDeskView.current)}<C {store}/>{/if}
  {:else if view.page==='storage'}{#if StoragePageView.current}{const C=$derived(StoragePageView.current)}<C {store}/>{/if}
  {:else if view.page==='cad'}{#if CadDesignerView.current}{const C=$derived(CadDesignerView.current)}<C {store}/>{/if}
  {:else if view.page==='dies'}{#if DiesPageView.current}{const C=$derived(DiesPageView.current)}{#key store.company.id}<C {store} writable={canWrite(user.role,'dies')}/>{/key}{/if}
  {:else if view.page==='purity'}{#if TouchPageView.current}{const C=$derived(TouchPageView.current)}{#key `${store.company.id}/${store.metal}`}<C {store} writable={canWrite(user.role,'invoices')}/>{/key}{/if}
  {:else if view.page==='pdf-maker'}{#if PdfMakerView.current}{const C=$derived(PdfMakerView.current)}{#key store.company.id}<C {store}/>{/key}{/if}
  {:else if view.page==='links'}{#if LinksPageView.current}{const C=$derived(LinksPageView.current)}{#key store.company.id}<C {store} writable={canWrite(user.role,'products')}/>{/key}{/if}
  {:else if view.page==='ai'}{#if StatisticsPageView.current}{const C=$derived(StatisticsPageView.current)}{#key `${store.company.id}/${store.metal}`}<C {store}/>{/key}{/if}
  {:else if view.page==='predictions'}<p class="label rounded-lg border px-4 py-10 text-center">Predictions are now on the Statistics page…</p>
  {:else if view.page==='liverates'}{#if canLiveRate(user)}{#if LiveRatesView.current}{const C=$derived(LiveRatesView.current)}<C/>{/if}{:else}<p class="label rounded-lg border px-4 py-10 text-center">Live rates are for the root account and the people it lets in.</p>{/if}
  {:else if view.page==='scanner'}{#if ScannerView.current}{const C=$derived(ScannerView.current)}<C records={store.records} dies={canRead(user.role,'dies')}/>{/if}
  {:else if view.page==='marginer'}{#if MarginerPageView.current}{const C=$derived(MarginerPageView.current)}<C {store} writable={canWrite(user.role,'products')}/>{/if}
  {:else if view.page==='processes'}{#if ProcessesPageView.current}{const C=$derived(ProcessesPageView.current)}<C {store} writable={canWrite(user.role,'products')}/>{/if}
  {:else if view.page==='melting'}{#if MeltingPageView.current}{const C=$derived(MeltingPageView.current)}<C {store} writable={canWrite(user.role,'commodities')}/>{/if}
  {:else if view.page==='process'}{#if ProcessPageView.current}{const C=$derived(ProcessPageView.current)}{#key `${view.product}/${view.customer}`}<C {store} productId={view.product} customer={view.customer} writable={canWrite(user.role,'products')} worksWritable={canWrite(user.role,'works')}/>{/key}{/if}
  {:else if view.page==='apps'}{#if AppsPageView.current}{const C=$derived(AppsPageView.current)}<C {user}/>{/if}
  {:else if view.page==='planner'}{#if PlannerPageView.current}{const C=$derived(PlannerPageView.current)}<C {store} writable={canWrite(user.role,'planner')}/>{/if}
  {:else if view.page==='reminders'}{#if canRead(user.role,'expenses')}{#if RemindersPageView.current}{const C=$derived(RemindersPageView.current)}<C {store} writable={canWrite(user.role,'expenses')}/>{/if}{:else}<p>Your role does not allow this.</p>{/if}
  <!-- The root console and backups are the master console's own service (master.<DOMAIN>, backend root.rs); this address has neither. -->
  {:else if (view.page==='backups'||view.page==='root')&&user.root}<div class="grid max-w-xl gap-2 rounded-lg border p-5"><p class="font-medium">The root console moved to its own address</p><p class="label">The root console and backups open only on the master console, with its own sign-in.</p><div><Button size="sm" href={masterUrl}>Open the master console</Button></div></div>
  {:else if view.page==='backups'}<p>Only the root account of AnnexOne can use backups.</p>
  {:else if view.page==='team'}{#if isAdmin}{#if TeamView.current}{const C=$derived(TeamView.current)}<C {store} current={user}/>{/if}{:else}<p>Ask your company owner to manage team access.</p>{/if}
  {:else if view.page==='activity'}{#if ActivityLogView.current}{const C=$derived(ActivityLogView.current)}<C canRead={isAdmin}/>{/if}
  {:else if view.page==='settings'}{#if SettingsPageView.current}{const C=$derived(SettingsPageView.current)}<C {store} canEdit={isAdmin} {logout}/>{/if}
  {:else if view.page==='apis'}{#if LabelApisView.current}{const C=$derived(LabelApisView.current)}<C {store} writable={canWrite(user.role,'printing')}/>{/if}
  {:else if view.page==='changelog'}{#if ChangelogPageView.current}{const C=$derived(ChangelogPageView.current)}<C/>{/if}
  {:else}<div class="grid justify-items-center gap-3 py-16 text-center"><p class="text-4xl font-semibold">404</p><p>This page does not exist.</p><Button href="/">Go to overview</Button></div>{/if}
 </main>{/key}
 <footer class="no-print hidden border-t border-zinc-200/70 bg-transparent px-4 py-3 md:px-6 lg:block">
  <div class="mx-auto flex max-w-7xl flex-wrap items-center justify-between gap-x-4 gap-y-1 text-xs text-muted-foreground">
   <span>© {new Date().getFullYear()} {store.company.name} · Powered by AnnexOne</span>
   <span class="flex flex-wrap items-center gap-x-3"><span class="inline-flex items-center gap-1.5"><span class="size-1.5 rounded-full bg-emerald-500 shadow-[0_0_0_3px_rgb(16_185_129/0.15)]"></span>Connected</span><span>Company ID {store.company.slug}</span><a href="/changelog" class="hover:text-black" title="What changed in each version">Version {appVersion} · Changelog</a><a href="/settings" class="hover:text-black">Settings</a>{#if gates.plans}<a href="/plans" class="hover:text-black">Plans</a>{/if}<a href="/downloads" class="hover:text-black">AnnexOne Desktop</a><a href="/privacy" class="hover:text-black">Privacy</a><a href="/terms" class="hover:text-black">Terms</a>{#if user.root}<a href={masterUrl} class="hover:text-black">Master console</a>{/if}</span>
  </div>
 </footer>
</div>
{#if view.page!=='form'}
 <nav class="tab-bar no-print" aria-label="Quick links">
  {#each tabBar(user) as t (t.href)}<a href={t.href} class="relative" aria-current={(t.href==='/'?route.path==='/':route.path===t.href||route.path.startsWith(t.href+'/'))?'page':undefined}><t.icon class="size-5"/><span class="max-w-full truncate px-1">{t.label}</span></a>{/each}
  <button type="button" aria-expanded={menu} aria-label="Open menu" onclick={()=>menu=true}><Menu class="size-5"/><span>Menu</span></button>
 </nav>
 {#if newKind}<a class="fab no-print" href={`/${kindPath(newKind)}/new`} aria-label={`New ${kindLabels[newKind].one.toLowerCase()}`} title={`New ${kindLabels[newKind].one.toLowerCase()}`}><Plus class="size-6"/></a>{/if}
{/if}

<Dialog.Root bind:open={statementOpen}><Dialog.Content class={['max-h-[92vh] overflow-y-auto',record?.kind==='customers'?'sm:max-w-5xl':'sm:max-w-4xl']}><Dialog.Header><Dialog.Title>Account statement</Dialog.Title><Dialog.Description>{record?.kind==='employees'?'Opening balance, works, work payments and running balance.':'Opening amount, invoices, payments and running balance.'}</Dialog.Description></Dialog.Header>{#if statementOpen&&record?.kind==='customers'&&CustomerStatementView.current}{const C=$derived(CustomerStatementView.current)}<C customer={record} company={store.company} {store} metal={store.metal}/>{:else if statementOpen&&record?.kind==='employees'&&EmployeeStatementView.current}{const C=$derived(EmployeeStatementView.current)}<C employee={record} company={store.company} records={store.near} metal={store.metal}/>{:else if statementOpen&&(record?.kind==='employees'?EmployeeStatementView:CustomerStatementView).failed}{@render notLoaded()}{/if}</Dialog.Content></Dialog.Root>
<Dialog.Root bind:open={keysOpen}><Dialog.Content class="max-h-[92vh] overflow-y-auto sm:max-w-lg"><Dialog.Header><Dialog.Title>Keyboard shortcuts</Dialog.Title><Dialog.Description>Alt shortcuts work anywhere; F keys and Alt S on a form.</Dialog.Description></Dialog.Header>
 {#each shortcuts as [group,rows]}<section class="grid gap-1"><h3 class="label font-medium tracking-wide uppercase">{group}</h3><dl class="grid gap-1">{#each rows as [keys,what]}<div class="flex items-center justify-between gap-3 border-b py-1 last:border-0"><dt>{what}</dt><dd class="flex shrink-0 gap-1">{#each keys.split(' ') as k}<kbd class="rounded border bg-muted px-1.5 py-0.5 text-xs font-medium">{k.replaceAll('_',' ')}</kbd>{/each}</dd></div>{/each}</dl></section>{/each}
</Dialog.Content></Dialog.Root>
{#if searchEver&&GlobalSearchView.current}{const C=$derived(GlobalSearchView.current)}<C {store} {user} bind:open={searchOpen}/>{/if}
{#if ratesEver&&canLiveRate(user)&&McxRatesView.current}{const C=$derived(McxRatesView.current)}<C bind:open={ratesOpen}/>{/if}
{#if store.unlocking&&FirmUnlockView.current}{const C=$derived(FirmUnlockView.current)}<C {store}/>{/if}
<!-- Private company login request when "Selected devices" is active and an unselected device enters valid credentials. -->
{#if user.role==='owner'&&asked}{const req=$derived(asked)}
<Dialog.Root open={true} onOpenChange={()=>{/* stays open until Block or Accept is chosen */}}>
 <Dialog.Content class="sm:max-w-md" showCloseButton={false} interactOutsideBehavior="ignore" escapeKeydownBehavior="ignore">
  <Dialog.Header>
   <Dialog.Title class="flex items-center gap-2"><ShieldAlert class="size-5 text-amber-600"/>Device login request</Dialog.Title>
   <Dialog.Description>A new device entered valid credentials for <strong>{req.companyName}</strong>, which is restricted to selected devices.{store.privacyRequests.length>1?` (${store.privacyRequests.length} waiting)`:''}</Dialog.Description>
  </Dialog.Header>
  <div class="flex items-center gap-3 rounded-lg border bg-muted/40 p-3">
   <span class="grid size-10 shrink-0 place-items-center rounded-lg bg-primary/10 text-primary"><Monitor class="size-5"/></span>
   <div class="min-w-0">
    <p class="truncate text-sm font-semibold">{req.deviceName}</p>
    <p class="label text-xs">This device requests to login to {req.companyName}.</p>
    <p class="label text-xs">Asked {new Date(req.at).toLocaleString(undefined,{dateStyle:'medium',timeStyle:'medium'})} · device <span translate="no">{req.deviceRef.slice(0,6).toUpperCase()}</span></p>
    <p class="mt-1 text-xs text-amber-800">Accept only if you, or someone you know, are signing in on it now.</p>
   </div>
  </div>
  <div class="flex justify-end gap-2">
   <Button type="button" variant="destructive" disabled={decisionBusy} onclick={()=>decideLogin(req.id,'block')}>Block</Button>
   <Button type="button" disabled={decisionBusy} onclick={()=>decideLogin(req.id,'accept')}>Accept</Button>
  </div>
 </Dialog.Content>
</Dialog.Root>
{/if}
<!-- Every account has a username: one made before it was asked for sets it here before going on (it cannot change later). -->
<Dialog.Root open={!user.username&&!store.access?.suspended} onOpenChange={()=>{/* stays open until a username is saved */}}><Dialog.Content class="sm:max-w-md" showCloseButton={false} interactOutsideBehavior="ignore" escapeKeydownBehavior="ignore"><Dialog.Header><Dialog.Title>Choose your username</Dialog.Title><Dialog.Description>Every account needs one: you sign in with it, and other businesses find you by it. It cannot change later, and only one account can hold it.</Dialog.Description></Dialog.Header>
 <form class="grid gap-3" onsubmit={saveUsername}><Input bind:value={username} aria-label="Username" required pattern={patterns.username} minlength={3} maxlength={30} autocapitalize="none" autocomplete="username" placeholder="ramesh.patel" title="3–30 letters, numbers, dots, hyphens or underscores"/>{#if usernameError}<p class="text-destructive text-sm" role="alert">{usernameError}</p>{/if}<div class="flex flex-wrap gap-2"><Button type="submit" disabled={busy}>{busy?'Saving…':'Save username'}</Button><Button type="button" variant="ghost" onclick={logout}>Log out</Button></div></form>
</Dialog.Content></Dialog.Root>
{#if reportEver&&ReportProblemView.current}{const C=$derived(ReportProblemView.current)}<C {store} bind:open={reporting}/>{/if}
<Dialog.Root open={!!affectedPopup?.length} onOpenChange={v=>{if(!v)affectedPopup=null}}>
 <Dialog.Content class="max-h-[85vh] overflow-y-auto sm:max-w-xl">
  <Dialog.Header>
   <!-- A confirmed purchase whose stock is on later bills cannot change its touch (the API refuses and names them). -->
   <Dialog.Title>{affectedBlocked?'This purity cannot change':'Affected invoices updated'}</Dialog.Title>
   <Dialog.Description>{affectedBlocked?'This confirmed purchase’s stock at that purity is already on these bills. Change or delete them first, then change the purchase.':'Because stock purity changed on this invoice, the in-store purity and stock of these bills were automatically updated to match.'}</Dialog.Description>
  </Dialog.Header>
  {#if affectedPopup?.length}
   <div class="grid gap-2">
    {#each affectedPopup as item, i (item.id+':'+item.productName+':'+i)}
     <a href={`/${item.kind}/${item.id}`} onclick={()=>affectedPopup=null} class="flex flex-wrap items-center justify-between gap-2 rounded-md border px-3 py-2 hover:bg-muted">
      <div class="min-w-0">
       <div class="font-medium tabular-nums">{item.code} · {item.productName}</div>
       <div class="label">{invoiceTypes[item.type]??item.type}{item.customerName?` · ${item.customerName}`:''} · {dateLabel(item.date)}</div>
      </div>
      <div class="shrink-0 rounded bg-muted px-2 py-1 text-xs font-medium tabular-nums">{percent(item.fromTouchBps)} → {percent(item.toTouchBps)}</div>
     </a>
    {/each}
   </div>
  {/if}
  <div class="flex justify-end"><Button onclick={()=>affectedPopup=null}>Done</Button></div>
 </Dialog.Content>
</Dialog.Root>
{/if}
