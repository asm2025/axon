const $ = (s) => document.querySelector(s);
const nav = {
  Home: "House",
  Tokens: "KeyRound",
  Teams: "UsersRound",
  Users: "Users",
  Audit: "ScrollText",
};
const people = [
  ["Axon Admin", "admin", "Admin", "Active"],
  ["Mira Chen", "mira", "Admin", "Active"],
  ["Jon Bell", "jon", "Member", "Active"],
  ["Elena Park", "elena", "Member", "Active"],
  ["Theo Kim", "theo", "Member", "Pending"],
  ["Ada Reed", "ada", "Member", "Pending"],
  ["Noah Ellis", "noah", "Member", "Disabled"],
];
const events = [
  [
    "UserPlus",
    "Ada Reed requested access",
    "First sign-in via Zitadel",
    "10:42",
  ],
  [
    "KeyRound",
    "Mira Chen created a gateway token",
    "Build runner · Platform",
    "09:18",
  ],
  ["UsersRound", "Jon Bell joined Platform", "Added by Axon Admin", "08:36"],
  ["ShieldCheck", "Elena Park was approved", "Approved by Mira Chen", "08:12"],
];
let mode = "System";
const system = matchMedia("(prefers-color-scheme: dark)");
function theme() {
  document.documentElement.dataset.theme =
    mode === "System"
      ? system.matches
        ? "dark"
        : "light"
      : mode.toLowerCase();
}
system.onchange = theme;
theme();
const switcher = () =>
  '<div class="switch" role="group" aria-label="Theme">' +
  ["System", "Light", "Dark"]
    .map(
      (m, i) =>
        `<button title="${m}" aria-label="${m}" aria-pressed="${mode === m}" onclick="mode='${m}';theme();this.parentElement.outerHTML=switcher()">${icons[["Monitor", "Sun", "Moon"][i]]}</button>`,
    )
    .join("") +
  "</div>";
const link = (page, label, cls = "") =>
  `<a href="#${page}" class="${cls}">${label}</a>`;
const avatar = (name) =>
  `<b class="avatar">${name
    .split(" ")
    .map((n) => n[0])
    .join("")}</b>`;
const identity = (name, id) =>
  `<div class="identity">${avatar(name)}<div><strong>${name}</strong><small>${id}@example.com</small></div></div>`;
const status = (s) =>
  `<span class="${s}">${{ Active: "●", Pending: "▲", Disabled: "○" }[s]} ${s}</span>`;
const activity = () =>
  events
    .map(
      ([icon, title, detail, time]) =>
        `<div class="row event">${icons[icon]}<div>${title}<small>${detail}</small></div><time>${time}</time></div>`,
    )
    .join("");
const section = (name, body, action = "") =>
  `<section><header><h2>${name}</h2>${action}</header>${body}</section>`;
const next = (page, label) => link(page, label + icons.ArrowRight, "next");
const relay = `<svg class="relay" viewBox="0 0 230 148" aria-hidden="true">
<defs><pattern id="dots" width="12" height="12" patternUnits="userSpaceOnUse"><circle cx="6" cy="6" r="1" fill="var(--line-strong)" opacity=".42"/></pattern></defs>
<rect width="100%" height="100%" fill="url(#dots)"/>
<g fill="none" stroke="var(--ink-muted)" stroke-width="2"><path d="M18 78H198M78 78C130 78 116 18 174 18H198M78 78C130 78 116 138 174 138H198"/>
<circle cx="78" cy="78" r="23" stroke-width="1" stroke-dasharray="2 4"/>
</g><g fill="var(--ink)"><circle cx="18" cy="78" r="4"/><circle cx="198" cy="78" r="6"/><circle cx="198" cy="18" r="6"/><circle cx="198" cy="138" r="6"/></g><circle cx="78" cy="78" r="10" fill="var(--ink)"/></svg>`;
function home() {
  const count = (s) => people.filter((p) => p[3] === s).length;
  const n = count("Pending");
  return `<div class="grid">
 ${section(
   "Approval queue",
   `<div class="queue">${relay}<div class="number">${n} <span>${n === 1 ? "request" : "requests"}</span></div>
 <p>${n ? "Review new accounts before they can use the gateway." : "All requests have been reviewed."}</p>
 ${link(n ? "Pending" : "Users", (n ? "Review requests" : "View users") + icons.ArrowRight, "primary")}</div>`,
 )}
 ${section(
   "Workspace",
   `<div class="number">${people.length} <span>users · 2 admins</span></div>
 <div class="bar">${people.map((p) => `<i class="${p[3]}"></i>`).join("")}</div>
 ${["Active", "Pending", "Disabled"].map((s) => link("Users", status(s) + "<code>" + count(s) + "</code>", "stat")).join("")}`,
   next("Users", "All users"),
 )}
 ${section("Recent activity", activity(), next("Audit", "Full audit log"))}
 ${section("Your account", identity(...people[0]) + `<div class="stat">Role <strong>Admin</strong></div><div class="stat">Status ${status("Active")}</div><div class="stat">Sign-in method ${link("Password", "Zitadel " + icons.ArrowUpRight)}</div><footer>${next("Tokens", "Gateway tokens")}${next("Teams", "Teams")}</footer>`)}
 </div>`;
}
function approve(i) {
  people[i][3] = "Active";
  events.unshift([
    "ShieldCheck",
    people[i][0] + " was approved",
    "Approved by Axon Admin",
    "Now",
  ]);
  render();
}
function users(pending) {
  const rows = people
    .map(([name, id, role, state], i) =>
      pending && state !== "Pending"
        ? ""
        : `<div class="row user">${identity(name, id)}<span>${role}</span>${status(state)}${state === "Pending" ? `<button class="outline" onclick="approve(${i})">Approve</button>` : ""}</div>`,
    )
    .join("");
  return section(
    pending ? "Pending requests" : "All users",
    rows || "<p>All requests have been reviewed.</p>",
    next(pending ? "Users" : "Pending", pending ? "All users" : "Pending only"),
  );
}
const pages = {
  Home: home,
  Users: () => users(false),
  Pending: () => users(true),
  Audit: () => section("Today · UTC", activity()),
  Tokens: () =>
    section(
      "Gateway tokens",
      ["Build runner", "Local development"]
        .map(
          (t, i) =>
            `<div class="row">${icons.KeyRound}${t}<code>ax_••••••••${i ? "9bd2" : "3f9a"}</code>${status("Active")}</div>`,
        )
        .join(""),
    ),
  Teams: () =>
    section(
      "Your teams",
      ["Platform", "Research"]
        .map(
          (t, i) =>
            `<div class="row">${icons.UsersRound}${t}<code>${i ? 2 : 3} members</code>${i ? "Member" : "Owner"}</div>`,
        )
        .join(""),
    ),
};
const forms = {
  Password: ["Password"],
  Change: ["Current password", "New password", "Confirm new password"],
  Reset: ["New password", "Confirm new password"],
  Register: ["Password", "Confirm password"],
  Local: ["Local key"],
  Email: [],
};
const titles = {
  Password: "Sign in to axon",
  Change: "Change password",
  Reset: "Set a new password",
  Register: "Create account",
  Local: "Sign in with a local key",
  Email: "Verify your email",
};
function auth(page) {
  return `<main class="auth"><header>${link("Home", icons.lockup, "brand")}</header><section>
 <div class="eyebrow">${page === "Local" ? "axon" : "Zitadel"} · development</div><h1>${titles[page]}</h1>
 ${
   page === "Email"
     ? '<p>Enter this code to verify your email address for axon.</p><div class="number">482 196</div><p>If you didn’t request this code, you can ignore this email.</p>'
     : `<p>admin@example.com</p>
 ${forms[page].map((label) => `<div class="field"><label>${label}<input type="password" autocomplete="off"></label></div>`).join("")}
 ${link(page === "Register" ? "Email" : "Home", page === "Password" || page === "Local" ? "Sign in" : "Continue", "primary")}`
 }
 </section><footer>${Object.keys(forms)
   .map((k) => link(k, k === "Password" ? "Sign in" : titles[k]))
   .join(
     "",
   )}</footer><small>Design preview · Use sample values only.</small></main>`;
}
function render() {
  const page = location.hash.slice(1) || "Home";
  const active = page === "Pending" ? "Users" : page;
  document.title = (titles[page] || active) + " · axon";
  const date = new Date();
  $("#app").innerHTML = Object.hasOwn(forms, page)
    ? auth(page)
    : `
 <aside><header>${link("Home", icons.lockup, "brand")}<code>development</code></header>
 <nav>${Object.entries(nav)
   .map(
     ([k, i]) =>
       (k === "Users" ? '<div class="eyebrow">Admin</div>' : "") +
       link(
         k,
         icons[i] + "<span>" + k + "</span>",
         active === k ? "selected" : "",
       ),
   )
   .join("")}</nav>
 <div class="bottom">${identity(...people[0])}${link("Password", icons.LogOut + " Sign out")}</div></aside>
 <main><header class="top"><div><div class="eyebrow">${date.toLocaleDateString("en-US", { weekday: "long", month: "long", day: "numeric", year: "numeric" })}</div>
 <h1>${page === "Home" ? "Good " + (date.getHours() < 12 ? "morning" : date.getHours() < 18 ? "afternoon" : "evening") + ", Axon Admin" : active}</h1></div>
 ${page === "Home" ? link("Tokens", icons.KeyRound + " Gateway tokens", "outline") : next("Home", "Home")}</header>
 ${Object.hasOwn(pages, page) ? pages[page]() : home()}</main>`;
  $("#app").insertAdjacentHTML("afterbegin", switcher());
  window.scrollTo(0, 0);
}
window.onhashchange = render;
render();
