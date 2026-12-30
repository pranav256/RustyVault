const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const html = fs.readFileSync(path.join(__dirname, '../docs/razkeep-concepts.html'), 'utf8');
const script = html.slice(html.indexOf('<script>') + 8, html.indexOf('</script>'));

function fixture(saved = null) {
  const nodes = new Map();
  const handlers = {};
  const selectors = new Map();
  const storage = new Map(saved ? [['razkeep-design-shortlist', saved]] : []);
  const document = {
    querySelectorAll: selector => selectors.get(selector) || [],
    querySelector: selector => selectors.get(selector)?.[0] || null,
    getElementById: id => {
      if (!nodes.has(id)) nodes.set(id, {
        innerHTML: '', textContent: '', value: '', hidden: false,
        setAttribute(name, value) { this[name] = value; },
      });
      return nodes.get(id);
    },
    addEventListener: (event, handler) => { handlers[event] = handler; },
  };
  const localStorage = { getItem: key => storage.get(key), setItem: (key, value) => storage.set(key, value) };
  const context = vm.createContext({ document, localStorage, Set });
  vm.runInContext(script, context);
  return {
    nodes, handlers, storage, selectors,
    run: source => vm.runInContext(source, context),
    click: dataset => handlers.click({ target: { closest: () => ({ dataset }) } }),
    grant: (index, checked) => handlers.change({ target: { dataset: { grant: String(index) }, checked } }),
  };
}

test('all 25 directions are available with vault, access and extension views', () => {
  const { nodes, run, click } = fixture();
  assert.equal(run('profiles.length'), 25);
  assert.equal(run('profiles.filter(p => p.mode === "dark").length'), 20);
  click({ galleryFilter: 'all' });
  assert.equal((nodes.get('gallery').innerHTML.match(/data-concept=/g) || []).length, 25);
  const compositions = new Set();
  for (let number = 1; number <= 25; number++) {
    const id = String(number).padStart(2, '0');
    click({ open: id });
    click({ surface: 'vault' });
    const markup = nodes.get('stage').innerHTML;
    assert.ok(markup.includes('product s' + id));
    assert.ok(markup.includes('github.com'));
    assert.ok(!markup.includes('<main'));
    compositions.add(markup.replace(/s\d\d/g, '').replace(/Razkeep [^"<>]+ vault study/g, 'Razkeep vault study'));
    click({ surface: 'access' });
    assert.ok(nodes.get('stage').innerHTML.includes('Local MCP'));
    click({ surface: 'extension' });
    assert.ok(nodes.get('stage').innerHTML.includes('Browser popup'));
  }
  assert.equal(compositions.size, 25);
});

test('the new five open first and originals, modes and shortlist remain available', () => {
  const { nodes, run, click } = fixture('["02","23"]');
  const ids = () => [...nodes.get('gallery').innerHTML.matchAll(/data-concept="(\d+)"/g)].map(match => match[1]);
  assert.deepEqual(ids(), ['21', '22', '23', '24', '25']);
  assert.equal(nodes.get('gallery-count').textContent, '5 directions');
  click({ galleryFilter: 'originals' });
  assert.equal(ids().length, 20);
  assert.equal(ids()[0], '01');
  assert.equal(ids().at(-1), '20');
  click({ galleryFilter: 'dark' });
  assert.equal(ids().length, 20);
  click({ galleryFilter: 'light' });
  assert.equal(ids().length, 5);
  click({ galleryFilter: 'shortlist' });
  assert.deepEqual(ids(), ['02', '23']);
  click({ galleryFilter: 'invalid' });
  assert.equal(run('state.galleryFilter'), 'shortlist');
  click({ galleryFilter: 'new' });
  click({ open: '24' });
  click({ action: 'gallery' });
  assert.deepEqual(ids(), ['21', '22', '23', '24', '25']);
});

test('MCP starts off and enabling it grants no credential access', () => {
  const { nodes, run, click, grant } = fixture();
  click({ open: '01' });
  click({ surface: 'access' });
  assert.equal(run('state.mcp'), false);
  assert.equal(run('currentGrants().size'), 0);
  assert.ok(nodes.get('stage').innerHTML.includes('<fieldset class="permissions" disabled>'));
  grant(0, true);
  assert.equal(run('currentGrants().size'), 0);
  click({ action: 'use' });
  assert.match(nodes.get('feedback').textContent, /MCP is off/);
  click({ action: 'toggle-mcp' });
  assert.equal(run('currentGrants().size'), 0);
  assert.equal(run('canUse(0)'), false);
  assert.equal(run('canUse(1)'), false);
  assert.equal(run('canUse(99)'), false);
  assert.equal(run('canUse("__proto__")'), false);
});

test('GitHub grant permits repeated uses while Google and another agent stay private', () => {
  const { nodes, run, click, grant } = fixture();
  click({ open: '02' });
  click({ surface: 'access' });
  click({ action: 'toggle-mcp' });
  grant(0, true);
  assert.equal(run('canUse(0)'), true);
  assert.equal(run('canUse(1)'), false);
  click({ action: 'use' });
  click({ action: 'use' });
  assert.equal(run('state.uses'), 2);
  assert.match(nodes.get('feedback').textContent, /saved permission/);
  run('state.demoItem = 1');
  click({ action: 'use' });
  assert.equal(run('state.uses'), 2);
  assert.match(nodes.get('feedback').textContent, /Google is private/);
  click({ agent: 'remote' });
  assert.equal(run('canUse(0)'), false);
  assert.equal(run('currentGrants().size'), 0);
  run('state.demoItem = 0');
  click({ action: 'use' });
  assert.equal(run('state.uses'), 2);
  grant(0, true);
  click({ action: 'use' });
  assert.equal(run('state.uses'), 3);
  click({ agent: 'local' });
  assert.equal(run('canUse(0)'), true);
});

test('stopping MCP keeps grants, revocation blocks use, design switches retain setup', () => {
  const { nodes, run, click, grant } = fixture();
  click({ open: '03' });
  click({ action: 'toggle-mcp' });
  grant(0, true);
  click({ action: 'use' });
  click({ action: 'toggle-mcp' });
  assert.equal(run('currentGrants().has(0)'), true);
  assert.equal(run('canUse(0)'), false);
  click({ action: 'use' });
  assert.equal(run('state.uses'), 1);
  click({ action: 'next' });
  assert.equal(run('state.profile'), '04');
  assert.equal(run('state.mcp'), false);
  click({ action: 'toggle-mcp' });
  click({ action: 'use' });
  assert.equal(run('state.uses'), 2);
  grant(0, false);
  click({ action: 'use' });
  assert.equal(run('state.uses'), 2);
  assert.match(nodes.get('feedback').textContent, /private from this agent/);
});

test('search is escaped, websites remain searchable and unknown actions cannot change state', () => {
  const { nodes, run, click } = fixture();
  click({ open: '01' });
  run('state.query = ' + JSON.stringify('"><img src=x onerror=alert(1)>') + '; render()');
  const markup = nodes.get('stage').innerHTML;
  assert.ok(markup.includes('&lt;img'));
  assert.ok(!markup.includes('<img'));
  run("state.query = 'github'; state.filter = 'API key'; render()");
  assert.equal(run('matches().length'), 1);
  assert.equal(run('matches()[0].item.site'), 'github.com');
  run("state.query = 'missing'; render()");
  assert.match(nodes.get('stage').innerHTML, /No matching items/);
  click({ open: '<script>' });
  click({ agent: '__proto__' });
  click({ select: '-1' });
  assert.equal(run('state.profile'), '01');
  assert.equal(run('state.agent'), 'local');
  assert.equal(run('state.selected'), 0);
});

test('extension fill and both capture flows work with MCP off and never create grants', () => {
  const { nodes, run, handlers, click } = fixture();
  click({ open: '15' });
  click({ surface: 'extension' });
  click({ action: 'fill' });
  assert.match(nodes.get('feedback').textContent, /Simulated fill/);
  for (const scenario of ['capture', 'password']) {
    click({ extension: scenario });
    assert.match(nodes.get('stage').innerHTML, /Private from agents/);
    if (scenario === 'capture') assert.match(nodes.get('stage').innerHTML, /Choose an API destination/);
    nodes.set('key-name', { value: '<img src=x onerror=alert(1)>' });
    let prevented = false;
    handlers.submit({ target: { id: 'capture-form' }, preventDefault: () => { prevented = true; } });
    assert.ok(prevented);
    assert.match(nodes.get('feedback').textContent, /^Simulated save/);
    assert.match(nodes.get('feedback').textContent, /No key or password was captured or stored/);
    assert.equal(nodes.get('feedback').innerHTML, '');
    assert.equal(run('currentGrants().size'), 0);
    assert.equal(run('state.mcp'), false);
  }
});

test('shortlist persists old design IDs and navigation wraps across all 25', () => {
  const { nodes, run, click, storage } = fixture('["02","bogus","20"]');
  assert.equal(run('state.picks.size'), 2);
  click({ pick: '05' });
  assert.deepEqual(JSON.parse(storage.get('razkeep-design-shortlist')), ['02', '20', '05']);
  click({ galleryFilter: 'shortlist' });
  assert.equal((nodes.get('gallery').innerHTML.match(/data-concept=/g) || []).length, 3);
  click({ galleryFilter: 'all' });
  assert.equal((nodes.get('gallery').innerHTML.match(/data-concept=/g) || []).length, 25);
  click({ open: '20' });
  click({ action: 'next' });
  assert.equal(run('state.profile'), '21');
  click({ action: 'previous' });
  assert.equal(run('state.profile'), '20');
  click({ open: '25' });
  click({ action: 'next' });
  assert.equal(run('state.profile'), '01');
  click({ action: 'previous' });
  assert.equal(run('state.profile'), '25');
});

test('keyboard focus skips hidden thumbnails and recovers after shortlist removal', () => {
  const { selectors, run } = fixture();
  let focused = '';
  selectors.set('[data-select="0"]', [
    { closest: () => ({}), focus: () => { focused = 'hidden preview'; } },
    { closest: () => null, focus: () => { focused = 'visible item'; } },
  ]);
  run(`focusControl('[data-select="0"]')`);
  assert.equal(focused, 'visible item');
  selectors.set('[data-gallery-filter="new"]', [
    { focus: () => { focused = 'gallery filter'; } },
  ]);
  run(`focusControl('[data-pick="removed"]')`);
  assert.equal(focused, 'gallery filter');
});
