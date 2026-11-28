console.log(import.meta.url.startsWith("file:///"), import.meta.url.endsWith("/tests/js/meta.js"), import.meta.main)
console.log(import.meta.filename.endsWith("/tests/js/meta.js"), import.meta.dirname.endsWith("/tests/js"), import.meta.file, import.meta.dir === import.meta.dirname, import.meta.path === import.meta.filename)
