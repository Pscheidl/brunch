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
const frameUrl = base + '/analytics/frame.html'
const collect = 'https://www.google-analytics.com/g/collect'
// Emulate the loaded tag consuming existing and future gtag() commands.
const mockTag = `(() => {
  const layer = window.dataLayer = window.dataLayer || []
  function record(command) {
    if (command[0] === 'event' && command[1] === 'page_view') {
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
      google.push({ source: request.frame().url(), url: url.href, referrer: request.headers().referer })
      return route.fulfill({ contentType: 'application/javascript', body: mockTag })
    }
    if (url.href === collect && request.method() === 'POST') {
      google.push({ source: request.frame().url(), url: url.href, referrer: request.headers().referer })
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
  assert(shop.google.every(r => r.source === frameUrl), 'Google must only load inside the analytics frame')
  assert(!JSON.stringify(shop.google).includes(marker), 'Private URL leaked in Google requests')
}

async function quietPage(shop, path) {
  const before = shop.google.length
  await visit(shop.page, path)
  assert.equal(shop.google.length, before, 'Unexpected analytics on ' + path)
  assert(!await shop.page.locator('#analytics-consent').isVisible(), 'Unexpected consent banner on ' + path)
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
    await quietPage(desktop, '/')
    assert.equal(await desktop.page.getByRole('button', { name: 'Nastavení cookies' }).count(), 0)
    await saveId(admin, id)
    await admin.reload()
    assert.equal(await admin.getByLabel('ID měření', { exact: true }).inputValue(), id)

    // The server-rendered catalog can receive visitors before the interactive shop starts.
    const early = await fixture(browser, 1280)
    try {
      await early.context.route(url => url.pathname.endsWith('.wasm') ||
        ['/api/products', '/api/settings', '/api/delivery-options'].includes(url.pathname),
      route => route.abort('failed'))
      await visit(early.page, '/')
      assert.equal(await early.page.locator('#client-content').count(), 0)
      assert.equal(early.google.length, 0)
      await early.page.getByRole('button', { name: 'Odmítnout', exact: true }).click()
      assert.equal(early.google.length, 0)
      await early.page.getByRole('button', { name: 'Nastavení cookies', exact: true }).click()
      await pageView(early, () => early.page.getByRole('button', { name: 'Povolit měření', exact: true }).click(), '/')
      await pageView(early, () => early.page.reload(), '/')
      assert.equal(await early.page.locator('#client-content').count(), 0)
      assert.deepEqual(early.unexpected, [])
    } finally { await early.context.close() }

    const shop = desktop.page
    const landing = '/?utm_source=newsletter&utm_medium=email&utm_campaign=prosinec&misc=' + marker
    const response = await visit(shop, landing, { referer: base + '/customer/?invoice=' + marker })
    assert.match(response.headers()['content-security-policy'], /connect-src 'self'/)
    assert(!response.headers()['content-security-policy'].includes('googletagmanager'))
    await shop.getByRole('button', { name: 'Povolit měření', exact: true }).waitFor()
    assert.equal(desktop.google.length, 0)
    await pageView(desktop, () => shop.getByRole('button', { name: 'Povolit měření', exact: true }).click(), '/')
    const landingView = desktop.views.at(-1)
    assert.equal(landingView.campaign_source, 'newsletter')
    assert.equal(landingView.campaign_medium, 'email')
    assert.equal(landingView.campaign_name, 'prosinec')
    assert.equal(landingView.page_referrer, '', 'The private customer referrer should be discarded')
    assert(desktop.google.some(r => new URL(r.url).searchParams.get('id') === id), 'Expected configured GA tag')
    const frame = shop.frame({ url: frameUrl })
    assert(frame, 'Expected a separate analytics frame')
    const commands = await frame.evaluate(() => Array.from(window.dataLayer, item => Array.from(item)))
    const config = commands.find(c => c[0] === 'config' && c[1] === id)
    assert.equal(config?.[2]?.send_page_view, false, 'Automatic page views would duplicate explicit events')
    const defaultsIndex = commands.findIndex(c => c[0] === 'set')
    assert(defaultsIndex >= 0 && defaultsIndex < commands.findIndex(c => c[0] === 'js'))
    assert.equal(commands[defaultsIndex][1].send_page_view, false)
    assert.equal(commands[defaultsIndex][1].page_location, base + '/')
    assert.equal(commands[defaultsIndex][1].cookie_prefix, 'brunch')
    assert.equal(await frame.evaluate(() => typeof window.gtag), 'function')
    await desktop.context.addCookies([{ name: 'brunch_ga', value: 'test-client-id', url: base }])
    assert(!JSON.stringify(commands).includes(marker), 'Private metadata leaked into tag configuration')
    const frameResponse = await desktop.context.request.get(frameUrl, { maxRedirects: 0 })
    assert.match(frameResponse.headers()['content-security-policy'], /script-src 'self' https:\/\/www\.googletagmanager\.com/)
    await pageView(desktop, () => shop.reload(), '/')
    assert((await desktop.context.cookies()).some(cookie => cookie.name === 'brunch_ga' && cookie.value === 'test-client-id'))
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
    await pageView(desktop, () => shop.goto(base), '/')

    const mobile = await fixture(browser, 360)
    await visit(mobile.page, '/')
    const reject = mobile.page.getByRole('button', { name: 'Odmítnout', exact: true })
    await reject.waitFor()
    assert(await mobile.page.evaluate(() => document.documentElement.scrollWidth <= innerWidth))
    await reject.click()
    await quietPage(mobile, '/')
    assert.equal(mobile.google.length, 0)
    await mobile.page.getByRole('button', { name: 'Nastavení cookies', exact: true }).click()
    await pageView(mobile, () => mobile.page.getByRole('button', { name: 'Povolit měření', exact: true }).click(), '/')
    await mobile.page.getByRole('button', { name: 'Nastavení cookies', exact: true }).click()
    const beforeWithdrawal = mobile.google.length
    await mobile.context.addCookies([{ name: '_ga', value: 'legacy-fixture', url: base },
      { name: '_ga_TEST123456', value: 'legacy-fixture', url: base }])
    await reject.click()
    await idle(mobile.page)
    assert.equal(mobile.google.length, beforeWithdrawal)
    assert(!mobile.page.frame({ url: frameUrl }), 'Withdrawing consent must remove the Google tag')
    assert(!(await mobile.context.cookies()).some(c => c.name === '_ga' || c.name === '_ga_TEST123456'))
    await quietPage(mobile, '/')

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
