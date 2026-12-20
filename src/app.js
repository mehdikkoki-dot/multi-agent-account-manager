import { invoke } from "@tauri-apps/api/core";
import { company, round, mention } from "./company.js";
import { telegram, web, errors } from "./transport.js";
const config = JSON.stringify(company);
if (localStorage.getItem(company.name) !== config)
  localStorage.setItem(company.name, config);
const group = JSON.parse(localStorage.getItem("Sawti Company"));
const names = group.members.map((m) => m.name);
const titles = ["المدير", "الباحث", "الأساس", "التحليل", "المراجع"];
const paths = [
  "M3 10L12 3l9 7v11h-6v-8H9v8H3Z",
  "M3 4h18v13H9l-6 4Z M8 9h8M8 13h5",
  "M3 20q0-8 7-8t7 8M10 3a4 4 0 1 0 .01 0M17 5q6 3 0 6m1 2q4 1 4 7",
  "M3 7h6m5 0h7M3 17h10m5 0h3M9 4h5v6H9zM13 14h5v6h-5z",
];
const pages = ["المؤسسة", "المحادثة", "الأعضاء", "الإعدادات"];
const main = document.querySelector("main");
let page = 0,
  status = {},
  active = "",
  chat = [],
  work = [],
  notice = "";
const esc = (s) =>
  String(s)
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;");
function render() {
  document.querySelector("nav").innerHTML = pages
    .map(
      (p, i) =>
        `<button data-page="${i}" class="${(page === 4 ? 1 : page) === i ? "active" : ""}"><svg viewBox="0 0 24 24"><path d="${paths[i]}"/></svg>${p}</button>`,
    )
    .join("");
  const queue =
    active && pending.length
      ? "<small>يستنى دوره · " + pending.join(" · ") + "</small>"
      : "";
  const rows = names.map(
    (n, i) =>
      `<button class="row ${i ? "" : "lead"}" data-name="${n}"><i>${n[0]}</i><div><b>${n}</b><small>${titles[i]} · ${["Muse", "Muse", "Telegram", "Web", "ChatGPT"][i]}</small></div><strong class="${status[n] ? "active" : ""}">${active === n ? "يخدم الآن" : pending.includes(n) ? "يستنى دوره" : status[n] ? (n === "DeepSeek" ? "Signed in" : "مفعّل") : i === 2 ? "ينتظر الجسر" : "ينتظر تسجيل"}</strong></button>`,
  );
  const messages = (list) =>
    list
      .map(
        ([n, t]) =>
          `<article><b>${n}</b><div dir="auto">${esc(t)}</div></article>`,
      )
      .join("");
  main.innerHTML =
    "<h1>" +
    [
      "رئيسية المؤسسة",
      "محادثة المجموعة",
      "الأعضاء والأدوار",
      "الإعدادات",
      "شوف خدمة الفريق",
    ][page] +
    "</h1>" +
    [
      rows[0] +
        "<h2>فريق العمل</h2>" +
        rows.slice(1).join("") +
        '<button class="primary" data-page="1">افتح محادثة المجموعة</button>',
      "<small>" +
        (active ? "يخدم الآن · " + active : "ما كاش مهمة جارية") +
        "</small>" +
        queue +
        '<button class="link" data-page="4">شوف خدمة الفريق</button>' +
        messages(chat) +
        (active
          ? '<button class="primary" id="stop">إيقاف</button>'
          : '<small>التفاصيل تروح لأعضاء الفريق. ما تكتبش معلومات خاصة.</small><textarea dir="auto" placeholder="اكتب مهمتك لـ Jett"></textarea><button class="primary" id="send">ابعث المهمة</button>'),
      "<small>Commander · اضغط على العضو باش تفتح حسابه</small>" +
        rows.join(""),
      "<small>" +
        (status.Instinct ? "الجسر مربوط" : "ينتظر الجسر") +
        '</small><h2>جسر Instinct</h2><p>فعّل التواصل بين البوتات في BotFather. التوكن يتحفظ في جهازك.</p><input type="password" autocomplete="off" placeholder="توكن بوت Telegram" dir="ltr"><button id="save" class="primary">تحقّق واربط</button>',
      '<button class="link" data-page="1">رجوع للمحادثة</button>' +
        (messages(work) ||
          "<p>هنا تلقى النتائج والمراجعات كي تبدأ المهمة.</p>"),
    ][page] +
    '<output role="status">' +
    esc(notice) +
    "</output>";
}
let pending = [],
  controller,
  requestKey = "",
  checking = false;
async function io(action, name, text = "", key = "") {
  if (!window.__TAURI_INTERNALS__) throw Error(errors.device);
  try {
    return JSON.parse(
      (await invoke("company", { action, name, text, key })).json,
    );
  } catch (code) {
    throw Error(errors[code] || errors.site);
  }
}
async function refresh() {
  if (checking || controller || !window.__TAURI_INTERNALS__) return;
  checking = true;
  const before = JSON.stringify(status);
  try {
    for (const n of names) status[n] = await io("status", n).catch(() => false);
    if (
      !controller &&
      before !== JSON.stringify(status) &&
      ([0, 2].includes(page) ||
        (page === 3 &&
          !document.querySelector("input")?.value &&
          document.activeElement?.tagName !== "INPUT"))
    )
      render();
  } finally {
    checking = false;
  }
}
async function run(q) {
  if (controller || !q) return;
  const c = (controller = new AbortController());
  const direct = mention(q);
  pending = direct ? [direct] : [...names, "Jett"];
  chat.push(["مهدي", q]);
  notice = "";
  try {
    await round(
      q,
      async (n, text, signal) => {
        active = n;
        pending.shift();
        render();
        const wrapped = (action, name, msg, key) => {
          requestKey = key;
          return io(action, name, msg, key);
        };
        return n === "Instinct"
          ? telegram(io, text, signal)
          : web(wrapped, n, text, signal);
      },
      (n, v, visible) => {
        (visible ? chat : work).push([n, v]);
      },
      c.signal,
    );
  } catch (e) {
    if (!c.signal.aborted) notice = active + " · " + e.message;
  } finally {
    if (controller === c) {
      active = "";
      pending = [];
      controller = null;
      render();
    }
  }
}
document.onclick = async (e) => {
  const b = e.target.closest("button");
  if (!b) return;
  const { name, page: to } = b.dataset;
  if (to !== undefined) {
    page = +to;
    notice = "";
    render();
    scrollTo(0, 0);
    return;
  }
  if (b.id === "stop" && controller) {
    controller.abort();
    io("cancel", active, "", requestKey).catch(() => {});
    controller = null;
    active = "";
    pending = [];
    notice = "حبسنا المهمة";
    render();
    return;
  }
  if (b.id === "send")
    return run(document.querySelector("textarea").value.trim());
  if (controller) {
    notice = "استنى حتى تكمل المهمة أو اضغط إيقاف";
    render();
    return;
  }
  try {
    if (name === "Instinct") {
      page = 3;
      notice = "";
      render();
      return;
    }
    if (name) {
      await io("open", name);
      return;
    }
    if (b.id === "save") {
      const field = document.querySelector("input");
      const value = field.value.trim();
      field.value = "";
      if (!/^[0-9]+:[A-Za-z0-9_-]{20,}$/.test(value))
        throw Error(errors.invalid);
      b.disabled = true;
      await io("save", "Instinct", value);
      status.Instinct = true;
      notice = "Telegram قبل التوكن. ردّ Instinct ما زال ما تأكّدش.";
      render();
    }
  } catch (e) {
    notice = e.message;
    render();
  }
};
render();
refresh();
setInterval(refresh, 5000);
