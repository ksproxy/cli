// A script that is not a module, in the head: it runs before the first draw and sets the theme chosen earlier (see theme.js).
for (const [, theme] of document.cookie.matchAll(/(?:^|; )ksproxy-theme=(light|dark)(?=;|$)/g)) document.documentElement.setAttribute('data-theme', theme);
