// Intl.Collator and localeCompare; intl.expected is what Node 26 prints.
const show = (value) => console.log(JSON.stringify(value))

const words = ["TikTok", "Смешное", "apple", "Äpfel", "zebra", "ёж", "еда", "Ёлка", "10", "9", "a10", "a9", "résumé", "resume", "Resume"]

show([...words].sort((a, b) => a.localeCompare(b)))
show([...words].sort((a, b) => a.localeCompare(b, "ru")))
show([...words].sort(new Intl.Collator("de").compare))
show([...words].sort(new Intl.Collator("en", { numeric: true }).compare))
show([..."bBaAcC"].sort(new Intl.Collator("en").compare).join(""))
show(["a", "A", "á"].map((x) => ["a", "A", "á"].map((y) => new Intl.Collator("en", { sensitivity: "base" }).compare(x, y))))
show(["a", "A", "á"].map((x) => ["a", "A", "á"].map((y) => new Intl.Collator("en", { sensitivity: "accent" }).compare(x, y))))
show(["a", "A", "á"].map((x) => ["a", "A", "á"].map((y) => x.localeCompare(y, "en", { sensitivity: "case" }))))
show(["a-b", "ab", "a b"].sort(new Intl.Collator("en", { ignorePunctuation: true }).compare))
show("a".localeCompare("b"), "b".localeCompare("a"), "a".localeCompare("a"))
show(new Intl.Collator("ru").resolvedOptions().sensitivity)

try {
  new Intl.Collator("en", { sensitivity: "loud" })
} catch (error) {
  show(error.name)
}
