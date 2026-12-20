export const errors = {
  invalid: "التوكن غلط أو تلغى. راجعه في BotFather.",
  missing: "دخل توكن بوت الجسر في الإعدادات.",
  storage: "ما قدرناش نحفظ التوكن في Keychain.",
  denied:
    "Telegram رفض الإرسال. تأكد من تفعيل التواصل عند الزوج ومن اسم Instinct.",
  conflict: "كاين webhook أو تطبيق آخر يقرا رسائل هاد البوت. خصّص بوت للجسر.",
  network: "الاتصال بـ Telegram تقطع. تأكد من الشبكة.",
  limit: "Telegram طلب الانتظار قبل إعادة المحاولة.",
  long: "المهمة طويلة على Telegram. قصّر النص.",
  login: "افتح حساب العضو وسجّل الدخول.",
  site: "ما لقيناش خانة الرسالة أو زر الإرسال في الموقع.",
  device: "الربط يحتاج نسخة iOS.",
};
const delay = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
export async function telegram(io, text, signal) {
  if (text.length > 4096) throw Error(errors.long);
  const sent = await io("dispatch", "Instinct", text);
  let offset = 0;
  while (true) {
    signal.throwIfAborted();
    let batch;
    try {
      batch = await io("updates", "Instinct", String(offset));
    } catch (e) {
      if (![errors.network, errors.limit].includes(e.message)) throw e;
      await delay(3000);
      continue;
    }
    signal.throwIfAborted();
    for (const { update_id, message: m } of batch) {
      offset = update_id + 1;
      if (
        m?.chat?.id === sent.chat.id &&
        m.from?.is_bot &&
        m.from.username?.toLowerCase() === "instinct_telegram_bot" &&
        m.reply_to_message?.message_id === sent.message_id &&
        m.text?.trim()
      )
        return m.text;
    }
  }
}
export async function web(io, n, text, signal) {
  const key = crypto.randomUUID();
  const send = await io("write", n, text, key);
  if (!send.ok) throw Error(errors[send.error] || errors.site);
  for (;;) {
    await delay(1200);
    signal.throwIfAborted();
    const r = await io("read", n, "", key);
    if (r.error) throw Error(errors[r.error] || errors.site);
    if (r.answer) return r.answer;
  }
}
