// Exercise the real WASM shop with local catalogue data and no external network.
const assert = require('node:assert/strict')
const path = require('node:path')
const { chromium } = require('playwright')

const origin = 'https://shop.example.test'
const dist = path.resolve('dist')
const choiceKey = 'brunch-cookie-consent-v1'
const basketKey = 'brunch-remembered-basket'
const product = {
  id: 4, name: 'Sendvičový box', variants: ['Šunka a sýr', 'Zeleninový'], category: 'Slané',
  description: 'Testovací svačina', tag: '', weight: '150 g', price_cents: 43000, ingredients: 'Pečivo',
  allergens: '1', image: '/images/brunch-spread.webp', active: true, stock: 10, version: 1
}

async function shop(browser) {
  const context = await browser.newContext({ viewport: { width: 1280, height: 900 }, locale: 'cs-CZ' })
  const errors = []
  context.on('page', page => page.on('pageerror', error => errors.push(error.message)))
  const api = {
    '/api/products': [product],
    '/api/auth/me': { error: 'Nepřihlášen' },
    '/api/settings': { delivery_fee_cents: 4900, delivery_postal_codes: ['11000'], google_analytics_measurement_id: '' },
    '/api/delivery-options': { dates: [], slots: [], postal_slots: {} },
    '/api/terms': { version: 1, title: 'Podmínky', content: 'Test', updated_at: '2026-11-21T12:00:00Z' }
  }
  await context.route('**/*', async route => {
    const url = new URL(route.request().url())
    if (url.origin === origin) {
      if (Object.hasOwn(api, url.pathname)) {
        return route.fulfill({ json: api[url.pathname], status: url.pathname === '/api/auth/me' ? 401 : 200 })
      }
      if (!url.pathname.startsWith('/api/')) {
        return route.fulfill({ path: path.join(dist, url.pathname === '/' ? 'index.html' : url.pathname) })
      }
    }
    errors.push(`Unexpected request ${url.origin}${url.pathname}`)
    return route.abort()
  })
  return { context, errors }
}

async function visit(context, now) {
  const page = await context.newPage()
  if (now) await page.clock.setFixedTime(now)
  await page.goto(origin)
  await page.locator('.product-card').waitFor()
  return page
}
const button = (scope, name) => scope.getByRole('button', { name, exact: true })
const banner = page => page.getByRole('region', { name: 'Souhlas s cookies' })
const local = (page, key) => page.evaluate(key => localStorage.getItem(key), key)
const itemCount = page => page.locator('.header-cart .cart-count').innerText()
const openCart = page => page.locator('.header-cart').click()
async function addItem(page) {
  await button(page, 'Vybrat variantu: Sendvičový box').click()
  const detail = page.getByRole('dialog', { name: product.name, exact: true })
  await detail.getByRole('combobox').selectOption('Zeleninový')
  await button(detail, 'Přidat Sendvičový box do košíku').click()
  await button(detail, 'Zavřít detail svačiny').click()
}
async function assertCookieButtons(page, width) {
  await page.setViewportSize({ width, height: 844 })
  const [yes, no] = await Promise.all(['Povolit', 'Odmítnout'].map(name => button(banner(page), name).boundingBox()))
  assert.ok(yes && no, `Both choices are visible at ${width}px`)
  assert.ok(no.x + no.width <= yes.x && no.y === yes.y, `Decline is on the left and accept on the right at ${width}px`)
  assert.ok(Math.abs(yes.width - no.width) <= 1 && yes.height === no.height, `Equal choice sizes at ${width}px`)
  assert.ok(yes.height >= 44 && [yes, no].every(box => box.x >= 0 && box.x + box.width <= width), `Both fit and are tappable at ${width}px`)
}

async function main() {
  const browser = await chromium.launch({ headless: true })
  try {
    const { context, errors } = await shop(browser)
    const page = await visit(context)
    await banner(page).waitFor()
    const choices = banner(page).getByRole('button')
    assert.deepEqual(await choices.allTextContents(), ['Odmítnout', 'Povolit'])
    assert.deepEqual(await choices.evaluateAll(buttons => buttons.map(button => {
      const style = getComputedStyle(button)
      return [style.backgroundColor, style.color]
    })), [['rgb(255, 255, 255)', 'rgb(36, 74, 50)'], ['rgb(3, 75, 38)', 'rgb(255, 255, 255)']])
    await choices.first().focus()
    await page.keyboard.press('Tab')
    assert.ok(await choices.last().evaluate(button => button.matches(':focus-visible')))
    assert.equal(await banner(page).getByRole('link').count(), 0)
    for (const width of [320, 390, 1280]) await assertCookieButtons(page, width)
    await addItem(page)
    assert.equal(await local(page, choiceKey), null)
    assert.equal(await local(page, basketKey), null)
    await openCart(page)
    assert.equal(await page.locator('.cart-memory, .cart-dialog [data-consent-status]').count(), 0)
    assert(!await page.locator('.cart-dialog').getByText(/zapamatovat košík|souhlas s cookies/i).count())
    await button(page, 'Pokračovat k doručení').click()
    await page.locator('.checkout-form').waitFor()
    assert.equal(await local(page, choiceKey), null, 'Ordering does not require the optional choice')
    await page.reload()
    await page.locator('.product-card').waitFor()
    assert.equal(await itemCount(page), '1', 'Ignoring still permits refresh in this tab')
    const emptyTab = await visit(context)
    assert.equal(await itemCount(emptyTab), '0', 'Without a choice a fresh tab starts empty')
    await button(banner(emptyTab), 'Odmítnout').click()
    await banner(page).waitFor({ state: 'hidden' })
    assert.equal(await local(page, basketKey), null)
    assert.equal(await itemCount(page), '1', 'Declining in a second tab keeps the active purchase')
    await emptyTab.close()
    await page.reload()
    await page.locator('.product-card').waitFor()
    assert.equal(await banner(page).count(), 0)
    assert.equal(await local(page, choiceKey), 'denied')

    const consentTab = await visit(context)
    await button(consentTab, 'Nastavení cookies').click()
    const beforeAccept = Date.now()
    await button(banner(consentTab), 'Povolit').click()
    await page.waitForFunction(key => localStorage.getItem(key) !== null, basketKey)
    await consentTab.close()
    const stored = JSON.parse(await local(page, basketKey))
    assert.deepEqual(stored.cart, { 4: 1 })
    assert.deepEqual(stored.variants, { 4: 'Zeleninový' })
    const week = 7 * 86400 * 1000
    assert.ok(stored.until >= beforeAccept + week && stored.until <= Date.now() + week)
    const restored = await visit(context)
    assert.equal(await banner(restored).count(), 0)
    assert.equal(await itemCount(restored), '1')
    await openCart(restored)
    assert.equal(await restored.locator('.cart-dialog .variant-selector select').inputValue(), 'Zeleninový')
    await button(restored, 'Zavřít košík').click()
    await button(restored, 'Nastavení cookies').click()
    await button(banner(restored), 'Odmítnout').click()
    assert.equal(await itemCount(restored), '1', 'Withdrawal keeps the active purchase')
    assert.equal(await local(page, basketKey), null, 'Withdrawal deletes the remembered basket across tabs')
    const afterWithdrawal = await visit(context)
    assert.equal(await itemCount(afterWithdrawal), '0')
    assert.equal(await banner(afterWithdrawal).count(), 0)
    await afterWithdrawal.close()
    await button(restored, 'Nastavení cookies').click()
    await button(banner(restored), 'Povolit').click()
    await openCart(restored)
    await button(restored, 'Odebrat celou položku: Sendvičový box').click()
    assert.equal(await local(restored, basketKey), null)
    await page.reload()
    await page.locator('.product-card').waitFor()
    assert.equal(await itemCount(page), '0', 'A stale tab never resurrects an emptied basket after refresh')
    await addItem(page)
    assert.ok(await local(page, basketKey), 'The common choice applies to newly added items')
    const afterExpiry = await visit(context, new Date(Date.now() + week + 60000))
    assert.equal(await itemCount(afterExpiry), '0', 'Expired basket is not restored')
    assert.equal(await local(afterExpiry, basketKey), null)
    assert.equal(await local(afterExpiry, choiceKey), 'granted', 'The shopping basket expires separately from the consent choice')
    assert.equal(await banner(afterExpiry).count(), 0)
    assert.deepEqual(errors, [])
    await context.close()

    const legacy = await shop(browser)
    const oldTab = await legacy.context.newPage()
    await oldTab.addInitScript(() => {
      localStorage.setItem('brunch-cart-v2', '{"4":2}')
      localStorage.setItem('brunch-variants', '{"4":"Šunka a sýr"}')
      localStorage.setItem('brunch-analytics-consent', 'granted')
      localStorage.setItem('brunch-analytics-consent-until', String(Date.now() + 86400000))
    })
    await oldTab.goto(origin)
    await oldTab.locator('.product-card').waitFor()
    await banner(oldTab).waitFor()
    assert.equal(await itemCount(oldTab), '2', 'An existing basket is retained in the current tab')
    for (const key of [basketKey, choiceKey, 'brunch-cart-v2', 'brunch-variants']) assert.equal(await local(oldTab, key), null)
    await button(banner(oldTab), 'Povolit').click()
    assert.deepEqual(JSON.parse(await local(oldTab, basketKey)).variants, { 4: 'Šunka a sýr' })
    assert.deepEqual(legacy.errors, [])
    await legacy.context.close()

    const previousCart = await shop(browser)
    const previousPage = await previousCart.context.newPage()
    await previousPage.addInitScript(() => {
      const until = Date.now() + 86400000
      localStorage.setItem('brunch-remember-cart-until', String(until))
      localStorage.setItem('brunch-remembered-basket', JSON.stringify({
        until, cart: { 4: 2 }, variants: { 4: 'Šunka a sýr' }
      }))
    })
    await previousPage.goto(origin)
    await previousPage.locator('.product-card').waitFor()
    assert.equal(await itemCount(previousPage), '2', 'Keep the earlier opt-in basket in this open tab')
    assert(await banner(previousPage).isVisible(), 'Cart-only consent does not grant the common permission')
    assert.equal(await local(previousPage, basketKey), null)
    const cleanPage = await visit(previousCart.context)
    assert.equal(await itemCount(cleanPage), '0', 'The migrated basket is not shared without the common choice')
    assert.deepEqual(previousCart.errors, [])
    await previousCart.context.close()

    const fullStorage = await shop(browser)
    await fullStorage.context.addInitScript(key => {
      const set = Storage.prototype.setItem
      Storage.prototype.setItem = function (name, value) {
        if (this === localStorage && name === key) throw new DOMException('Storage full', 'QuotaExceededError')
        return set.call(this, name, value)
      }
    }, basketKey)
    const limited = await visit(fullStorage.context)
    await addItem(limited)
    await button(banner(limited), 'Povolit').click()
    assert.equal(await local(limited, choiceKey), 'granted', 'A failed basket write must preserve the common choice')
    assert.equal(await local(limited, basketKey), null)
    await openCart(limited)
    await button(limited, 'Pokračovat k doručení').click()
    await limited.locator('.checkout-form').waitFor()
    assert.equal(await itemCount(limited), '1', 'A full localStorage does not prevent the order')
    assert.deepEqual(fullStorage.errors, [])
    console.log('Passed: two equal cookie choices with GA disabled, no cart prompt, decline, accept, expiry, withdrawal, variants, migration, refresh, new tabs and session-only ordering.')
  } finally { await browser.close() }
}
main().catch(error => { console.error(error); process.exitCode = 1 })
