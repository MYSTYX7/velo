'use strict';

const find = selector => document.querySelector(selector);
const all = selector => document.querySelectorAll(selector);
const root = document.documentElement;
const theme = find('#theme');
const dark = matchMedia('(prefers-color-scheme: dark)');

function updateTheme() {
  const isDark = root.dataset.theme ? root.dataset.theme === 'dark' : dark.matches;
  theme.querySelector('use').setAttribute('href', isDark ? '#sun' : '#moon');
  theme.setAttribute('aria-label', isDark ? 'Use light theme' : 'Use dark theme');
  theme.hidden = false;
  return isDark;
}
theme.addEventListener('click', () => {
  root.dataset.theme = updateTheme() ? 'light' : 'dark';
  updateTheme();
});
dark.addEventListener?.('change', updateTheme);
updateTheme();

const screenLink = find('.screen');
const screenshot = screenLink.querySelector('img');
const dialog = find('dialog');
const groupAlt = screenshot.alt;
all('.choices a').forEach(choice => choice.addEventListener('click', event => {
  if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
  event.preventDefault();
  all('.choices a').forEach(item => item.removeAttribute('aria-current'));
  choice.setAttribute('aria-current', 'true');
  screenLink.href = screenshot.src = choice.href;
  screenshot.alt = choice.href.endsWith('stickers.png')
    ? 'Velo sticker picker showing Recent, Favourites and sticker packs'
    : groupAlt;
  screenLink.setAttribute('aria-label', 'View ' + choice.textContent.toLowerCase() + ' screenshot at full size');
}));
if (dialog.showModal) {
  screenLink.addEventListener('click', event => {
    if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    event.preventDefault();
    const image = dialog.querySelector('img');
    image.src = screenshot.src;
    image.alt = screenshot.alt;
    dialog.showModal();
  });
  dialog.addEventListener('click', event => {
    if (event.target === dialog) dialog.close();
  });
}

// Platform hints only change the suggested link. Downloads always require a click.
const ua = navigator.userAgent;
const phone = /Android|iPhone|iPad|iPod|Mobile/i.test(ua)
  || (/Macintosh/.test(ua) && navigator.maxTouchPoints > 1);
const download = find('#download');
const other = find('#other');
const note = find('#note');
const windows = /Windows/.test(ua);
const apple = /Macintosh/.test(ua);
const linux = /Linux|X11/.test(ua) && !/CrOS/.test(ua);

function suggestPackage() {
  if (phone || !(windows || apple || linux)) return;
  const link = windows ? find('[data-package="win"]') : null;
  download.href = link ? link.href : apple ? '#mac' : '#linux-packages';
  download.querySelector('use').setAttribute('href', windows ? '#windows' : apple ? '#macos' : '#linux');
  download.querySelector('span').textContent = windows ? 'Download for Windows' : apple ? 'Mac downloads' : 'Linux downloads';
  note.textContent = windows ? 'Windows 10 or 11 · x64 · ' + link.querySelector('span').textContent + ' · Unsigned'
    : apple ? 'macOS 12 or newer · Apple silicon only' : 'Linux x86-64 · DEB, RPM, Arch and portable';
  other.href = '#files';
  other.firstChild.textContent = 'All downloads';
}
suggestPackage();

if (phone) {
  const page = 'https://ruchin-audichya.github.io/velo/';
  const share = find('.mobile-links');
  share.hidden = false;
  other.hidden = true;
  download.querySelector('span').textContent = 'View desktop downloads';
  note.textContent = 'Velo runs on a computer. Save this link for later.';
  find('#send').href = 'https://wa.me/?text=' + encodeURIComponent('Velo for desktop ' + page);
  find('#copy').addEventListener('click', async () => {
    try {
      await navigator.clipboard.writeText(page);
      note.textContent = 'Link copied. Open it on your computer.';
    } catch {
      const input = share.querySelector('input');
      input.value = page;
      input.hidden = false;
      input.focus();
      input.select();
      note.textContent = 'Copy the selected link to open it on your computer.';
    }
  });
}

// Static links remain usable without JavaScript, during uploads or if GitHub is offline.
// Accept a newer stable tag only when all eight packages and all manifests match.
const repo = 'Ruchin-Audichya/velo';
const releaseBase = 'https://github.com/' + repo + '/releases/';
const api = async path => {
  const response = await fetch('https://api.github.com/repos/' + repo + path,
    { credentials: 'omit', referrerPolicy: 'no-referrer' });
  if (!response.ok) throw Error('GitHub unavailable');
  return response.json();
};

function upgrade(release) {
  const current = find('[data-version]').textContent.slice(1);
  const match = /^v(\d+\.\d+\.\d+)$/.exec(release.tag_name);
  if (!match || release.prerelease || release.draft || !Array.isArray(release.assets)) return;
  const next = match[1];
  const version = current.split('.').map(Number);
  const changes = next.split('.').map((part, i) => Number(part) - version[i]);
  if (!(changes.find(value => value !== 0) > 0)) return;
  const complete = [];
  for (const anchor of all('[data-package]')) {
    const name = anchor.href.split('/').pop().replace(current, next);
    const url = releaseBase + 'download/v' + next + '/' + name;
    const asset = release.assets.find(file => file.name === name && file.browser_download_url === url);
    if (!asset || asset.state !== 'uploaded' || !(asset.size > 0)) return;
    complete.push({ anchor, url, size: asset.size });
  }
  complete.forEach(({ anchor, url, size }) => {
    anchor.href = url;
    const label = anchor.querySelector('span');
    if (label) label.textContent = (size / 1e6).toFixed(1) + ' MB';
  });
  all('[data-release]').forEach(link => link.href = releaseBase + 'tag/v' + next);
  all('[data-version]').forEach(label => label.textContent = 'v' + next);
  if (next.startsWith('1.8.') || Number(next.split('.')[0]) > 1 || Number(next.split('.')[1]) > 8) {
    find('figcaption b').textContent = 'Velo 1.8';
    find('.measure h3').textContent = 'Link preview cache · 1.8';
    find('#faq details:nth-of-type(4) summary').textContent = 'What changed in 1.8?';
    find('#faq details:nth-of-type(4) p').firstChild.textContent =
      'Velo 1.8 added multi-chat forwarding, keyboard navigation for Status and recent and favourite stickers. ';
  }
  suggestPackage();
}

if (location.protocol === 'https:') {
  api('/releases/latest').then(upgrade).catch(() => {});
  api('').then(data => {
    if (Number.isSafeInteger(data.stargazers_count) && data.stargazers_count > 0) {
      find('#stars').textContent = data.stargazers_count.toLocaleString('en');
      find('#stars').hidden = false;
    }
  }).catch(() => {});
  api('/releases?per_page=100').then(releases => {
    const count = releases.flatMap(release => release.assets)
      .filter(asset => !asset.name.startsWith('SHA256'))
      .reduce((total, asset) => total + asset.download_count, 0);
    if (Number.isSafeInteger(count) && count > 0) {
      find('#tally').textContent = count.toLocaleString('en')
        + ' package downloads across releases, including updates and repeat downloads.';
      find('#tally').hidden = false;
    }
  }).catch(() => {});
}
