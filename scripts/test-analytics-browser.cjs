// Real local site and database. All external traffic is intercepted before it leaves Chromium.
const assert = require('node:assert/strict')
const { chromium } = require('playwright')
const { adminTestPassword, loginAdministrator } = require('./admin-test-login.cjs')

assert(process.env.TEST_BASE_URL, 'Set TEST_BASE_URL to the disposable local Brunch Era server')
const target = new URL(process.env.TEST_BASE_URL)
assert(['http:', 'https:'].includes(target.protocol) && ['localhost', '127.0.0.1', '[::1]'].includes(target.hostname),
  'TEST_BASE_URL must point to a disposable local Brunch Era server')
const base = target.origin
const id = 'G-TEST123456'
const marker = 'private-fixture-value'
const tagUrl = 'https://www.googletagmanager.com/gtag/js?id=' + id
const collect = 'https://www.google-analytics.com/g/collect'
// Emulate the loaded tag consuming existing and future gtag() commands.
const mockTag = `(() => {
  const layer = window.dataLayer = window.dataLayer || []
  window.consentAtTagLoad = layer.find(command => command[0] === 'consent' && command[1] === 'default')?.[2]
  function record(command) {
    if (command[0] === 'event' && command[1] === 'page_view' && !window['ga-disable-${id}']) {
      fetch('${collect}', { method: 'POST', body: JSON.stringify(command[2]) })
    }
  }
  layer.forEach(record)
  const push = layer.push.bind(layer)
  layer.push = (...commands) => { const length = push(...commands); commands.forEach(record); return length }
})()`

async function fixture(browser, width) {
  const context = await browser.newContext({ viewport: { width, height: 900 }, locale: 'cs-CZ', serviceWorkers: 'block' })
  const google = [], views = [], unexpected = []
  await context.route('**/*', async route => {
    const request = route.request()
    const url = new URL(request.url())
    if (url.origin === base) return route.continue()
    if (url.origin === 'https://www.googletagmanager.com' && url.pathname === '/gtag/js') {
      google.push({ mainFrame: request.frame().parentFrame() === null, url: url.href, referrer: request.headers().referer })
      return route.fulfill({ contentType: 'application/javascript', body: mockTag })
    }
    if (url.href === collect && request.method() === 'POST') {
      google.push({ mainFrame: request.frame().parentFrame() === null, url: url.href, referrer: request.headers().referer })
      views.push(JSON.parse(request.postData()))
      return route.fulfill({ status: 200, contentType: 'text/plain', headers: { 'Access-Control-Allow-Origin': base }, body: 'ok' })
    }
    unexpected.push(url.origin + url.pathname)
    return route.abort()
  })
  const page = await context.newPage()
  page.setDefaultTimeout(10000)
  return { context, page, google, views, unexpected }
}

async function idle(page) {
  await page.waitForLoadState('networkidle')
}

async function visit(page, path, options = {}) {
  const response = await page.goto(base + path, options)
  assert(response?.ok(), 'Failed to load local page ' + path)
  await idle(page)
  return response
}

async function saveId(admin, value) {
  await admin.getByLabel('ID měření', { exact: true }).fill(value)
  const pending = admin.waitForResponse(r => r.url() === base + '/api/admin/site-settings' && r.request().method() === 'PUT')
  await admin.getByRole('button', { name: 'Uložit a zveřejnit', exact: true }).click()
  const response = await pending
  assert.equal(response.status(), 200, 'Could not save analytics setting')
  assert.equal((await response.json()).google_analytics_measurement_id, value)
}

async function pageView(shop, navigate, expectedPath) {
  const before = shop.views.length
  const pending = shop.page.waitForResponse(r => r.url() === collect && r.request().method() === 'POST')
  await navigate()
  await pending
  await idle(shop.page)
  assert.equal(shop.views.length, before + 1, 'Expected exactly one page_view at ' + expectedPath)
  const view = shop.views.at(-1)
  assert.equal(view.page_location, base + expectedPath)
  assert.equal(view.send_to, id)
  assert.equal(typeof view.page_referrer, 'string', 'An explicit safe referrer must be sent')
  assert(!JSON.stringify(view).includes(marker), 'Private fixture values leaked into page_view')
  assert(shop.google.every(r => r.mainFrame), 'Google tag must run in the main document')
  assert(!JSON.stringify(shop.google).includes(marker), 'Private URL leaked in Google requests')
}

function googleTags(shop) {
  return shop.google.filter(request => request.url === tagUrl)
}

async function assertNoAnalyticsCookies(shop) {
  const cookies = await shop.context.cookies()
  assert(!cookies.some(cookie => /^(?:brunch_ga|_ga)(?:_|$)/i.test(cookie.name)), 'Found analytics cookies without consent')
}

async function tagsInHead(response, page) {
  return page.evaluate(html => {
    const doc = new DOMParser().parseFromString(html, 'text/html')
    return Array.from(doc.head.querySelectorAll('script[src]'), tag => ({
      src: tag.getAttribute('src'), async: tag.async, referrerPolicy: tag.referrerPolicy
    }))
  }, await response.text())
}

async function publicWithoutConsent(shop, path, options) {
  const before = shop.google.length
  const response = await visit(shop.page, path, options)
  const tags = await tagsInHead(response, shop.page)
  const googleIndex = tags.findIndex(tag => tag.src === tagUrl)
  assert.equal(tags.filter(tag => tag.src === tagUrl).length, 1, 'Expected one literal Google tag in the served head')
  assert(tags[googleIndex].async)
  assert.equal(tags[googleIndex].referrerPolicy, 'no-referrer')
  const initIndex = tags.findIndex(tag => tag.src === '/analytics/initialize.js')
  assert(initIndex >= 0 && initIndex < googleIndex, 'Consent defaults must be initialized before the Google tag')
  assert.equal(shop.google.length, before + 1, 'Only the library should be fetched before consent')
  const request = shop.google.at(-1)
  assert.equal(request.url, tagUrl)
  assert(request.mainFrame)
  assert(!request.referrer)
  assert.equal(await shop.page.evaluate(() => window.consentAtTagLoad?.analytics_storage), 'denied',
    'The third-party script must observe denied storage at startup')
  assert.equal(await shop.page.evaluate(id => window['ga-disable-' + id], id), true)
  await assertNoAnalyticsCookies(shop)
  return response
}

async function quietPage(shop, path, { firstVisit = false } = {}) {
  const before = shop.google.length
  const response = await visit(shop.page, path)
  assert(!(await tagsInHead(response, shop.page)).some(tag => tag.src.includes('googletagmanager.com')))
  assert.equal(shop.google.length, before, 'Unexpected analytics on ' + path)
  const consent = shop.page.getByRole('region', { name: 'Souhlas s cookies' })
  assert.equal(await consent.isVisible(), firstVisit, 'Cookie banner visibility on ' + path)
}

async function main() {
  const browser = await chromium.launch({ headless: true })
  let original
  let admin
  try {
    const management = await fixture(browser, 1280)
    admin = management.page
    await loginAdministrator(admin, base, process.env.TEST_ADMIN_EMAIL || 'admin@example.test', adminTestPassword())
    await admin.getByRole('link', { name: 'Obecné nastavení webu', exact: true }).click()
    original = await admin.getByLabel('ID měření', { exact: true }).inputValue()
    if (original) await saveId(admin, '')
    const desktop = await fixture(browser, 1280)
    await quietPage(desktop, '/', { firstVisit: true })
    assert(await desktop.page.getByRole('button', { name: 'Nastavení cookies', exact: true }).isVisible())
    await saveId(admin, id)
    await admin.reload()
    assert.equal(await admin.getByLabel('ID měření', { exact: true }).inputValue(), id)

    // The server-rendered catalog can receive visitors before the interactive shop starts.
    const early = await fixture(browser, 1280)
    try {
      await early.context.route(url => url.pathname.endsWith('.wasm') ||
        ['/api/products', '/api/settings', '/api/delivery-options'].includes(url.pathname),
      route => route.abort('failed'))
      await publicWithoutConsent(early, '/')
      assert.equal(await early.page.locator('#client-content').count(), 0)
      await early.page.getByRole('button', { name: 'Odmítnout', exact: true }).click()
      assert.equal(early.google.length, 1)
      await early.page.getByRole('button', { name: 'Nastavení cookies', exact: true }).click()
      await pageView(early, () => early.page.getByRole('button', { name: 'Povolit', exact: true }).click(), '/')
      await pageView(early, () => early.page.reload(), '/')
      assert.equal(await early.page.locator('#client-content').count(), 0)
      assert.deepEqual(early.unexpected, [])
    } finally { await early.context.close() }

    const shop = desktop.page
    const landing = '/?utm_source=newsletter&utm_medium=email&utm_campaign=prosinec&misc=' + marker
    await publicWithoutConsent(desktop, landing, { referer: base + '/customer/?invoice=' + marker })
    await shop.getByRole('button', { name: 'Povolit', exact: true }).waitFor()
    await pageView(desktop, () => shop.getByRole('button', { name: 'Povolit', exact: true }).click(), '/')
    const landingView = desktop.views.at(-1)
    assert.equal(landingView.campaign_source, 'newsletter')
    assert.equal(landingView.campaign_medium, 'email')
    assert.equal(landingView.campaign_name, 'prosinec')
    assert.equal(landingView.page_referrer, '', 'The private customer referrer should be discarded')
    assert.equal(googleTags(desktop).length, 1, 'Granting consent must reuse the existing tag')
    const commands = await shop.evaluate(() => Array.from(window.dataLayer, item => Array.from(item)))
    const config = commands.find(c => c[0] === 'config' && c[1] === id)
    assert.equal(config?.[2]?.send_page_view, false, 'Automatic page views would duplicate explicit events')
    const defaultConsent = commands.findIndex(c => c[0] === 'consent' && c[1] === 'default' && c[2].analytics_storage === 'denied')
    const grant = commands.findIndex(c => c[0] === 'consent' && c[1] === 'update' && c[2].analytics_storage === 'granted')
    assert(defaultConsent >= 0 && defaultConsent < grant, 'Measurement must start with denied consent')
    assert.equal(await shop.evaluate(() => typeof window.gtag), 'function')
    await desktop.context.addCookies([{ name: 'brunch_ga', value: 'test-client-id', url: base }])
    assert(!JSON.stringify(commands).includes(marker), 'Private metadata leaked into tag configuration')
    await pageView(desktop, () => shop.reload(), '/')
    assert((await desktop.context.cookies()).some(cookie => cookie.name === 'brunch_ga' && cookie.value === 'test-client-id'))
    const beforeDialogs = desktop.google.length
    for (const [open, close] of [[/^Otevřít košík/, 'Zavřít košík'], ['Můj účet a objednávky', 'Zavřít účet']]) {
      await shop.getByRole('button', { name: open }).click()
      const dialog = shop.locator('dialog[open]')
      await dialog.waitFor()
      assert.equal(await shop.evaluate(id => window['ga-disable-' + id], id), true, 'Keep Google disabled inside private dialogs')
      if (close === 'Zavřít účet') await dialog.locator('input[type=email]').first().fill(marker + '@example.test')
      await dialog.getByRole('button', { name: close }).click()
      await idle(shop)
      assert.equal(desktop.google.length, beforeDialogs, 'Opening or closing a private dialog created analytics traffic')
    }
    const product = shop.locator('.product-card a.product-detail-link').first()
    await product.waitFor()
    const productPath = await product.getAttribute('href')
    assert.match(productPath, /^\/\?product=\d+$/)
    await pageView(desktop, () => product.click(), productPath)
    await pageView(desktop, () => shop.goBack(), '/')
    const terms = await (await desktop.context.request.get(base + '/api/terms')).json()
    await pageView(desktop, () => shop.goto(base + '/obchodni-podminky/?version=' + terms.version + '&misc=' + marker), '/obchodni-podminky/')

    for (const path of ['/?login_token=' + marker, '/?payment_return=' + marker, '/?signin=team', '/?checkout=1',
      '/team/#token=' + marker, '/customer/?invoice=' + marker, '/admin/']) {
      const privatePage = await desktop.context.newPage()
      try { await quietPage({ ...desktop, page: privatePage }, path) } finally { await privatePage.close() }
    }
    await quietPage(desktop, '/?payment_return=' + marker)
    const fragmentPage = await desktop.context.newPage()
    try {
      const beforeFragment = desktop.views.length
      await visit(fragmentPage, '/#' + marker)
      assert.equal(desktop.views.length, beforeFragment, 'Private fragments must remain unmeasured with saved consent')
      assert(!JSON.stringify(desktop.google).includes(marker))
    } finally { await fragmentPage.close() }
    await pageView(desktop, () => shop.goto(base), '/')

    const mobile = await fixture(browser, 360)
    await mobile.page.addInitScript(() => {
      localStorage.setItem('brunch-analytics-consent', 'granted')
      localStorage.setItem('brunch-analytics-consent-until', String(Date.now() + 86400000))
      localStorage.setItem('brunch-remember-cart-until', String(Date.now() + 86400000))
    })
    await publicWithoutConsent(mobile, '/')
    const reject = mobile.page.getByRole('button', { name: 'Odmítnout', exact: true })
    await reject.waitFor()
    assert(await mobile.page.evaluate(() => document.documentElement.scrollWidth <= innerWidth))
    await reject.click()
    await publicWithoutConsent(mobile, '/')
    assert(!await reject.isVisible(), 'A returning visitor who declined should keep that choice')
    await mobile.page.getByRole('button', { name: 'Nastavení cookies', exact: true }).click()
    await pageView(mobile, () => mobile.page.getByRole('button', { name: 'Povolit', exact: true }).click(), '/')
    await mobile.page.getByRole('button', { name: 'Nastavení cookies', exact: true }).click()
    const beforeWithdrawal = mobile.google.length
    await mobile.context.addCookies([{ name: '_ga', value: 'legacy-fixture', url: base },
      { name: '_ga_TEST123456', value: 'legacy-fixture', url: base }])
    await reject.click()
    await idle(mobile.page)
    assert.equal(mobile.google.length, beforeWithdrawal)
    assert.equal(await mobile.page.locator('head script').evaluateAll((scripts, url) => scripts.filter(s => s.src === url).length, tagUrl), 1)
    await assertNoAnalyticsCookies(mobile)
    await publicWithoutConsent(mobile, '/')

    await saveId(admin, '')
    await quietPage(desktop, '/')
    assert(!(await desktop.context.cookies()).some(cookie => cookie.name === 'brunch_ga'))
    assert.equal(management.google.length, 0, 'Analytics must never run in admin')
    for (const fixture of [management, desktop, mobile]) assert.deepEqual(fixture.unexpected, [])
    console.log('Passed: GA4 settings, consent, denial, withdrawal, mobile layout, private routes, sanitized page views and product history. Google traffic was intercepted.')
  } finally {
    try {
      if (original !== undefined) {
        await admin.reload()
        if (await admin.getByLabel('ID měření', { exact: true }).inputValue() !== original) await saveId(admin, original)
      }
    } finally { await browser.close() }
  }
}

main().catch(error => { console.error(error); process.exitCode = 1 })
