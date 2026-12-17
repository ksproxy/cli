// A script that is not a module, in the head: it runs before the first draw and sets the theme chosen earlier (see theme.js).
{
  const found = /(?:^|; )ksproxy-theme=(light|dark)(?:;|$)/.exec(document.cookie);
  if (found !== null) document.documentElement.setAttribute('data-theme', found[1]);
}
