// Run against a local Brunch server with a disposable database.
const assert = require('node:assert/strict')
const { chromium } = require('playwright')
const { adminTestPassword, loginAdministrator } = require('./admin-test-login.cjs')

const base = process.env.TEST_BASE_URL || 'http://127.0.0.1:3100'
const productsPath = '/api/admin/products'
const orderPath = productsPath + '/order'
const headers = { 'X-Brunch-Request': '1' }

function moved(ids, from, to) {
  const result = [...ids]
  result.splice(to, 0, ...result.splice(from, 1))
  return result
}

async function main() {
  const browser = await chromium.launch({ args: ['--no-sandbox'] })
  const admin = await browser.newPage({ viewport: { width: 1440, height: 1000 }, hasTouch: true })
  const shop = await browser.newPage()
  const errors = []
  for (const page of [admin, shop]) page.on('pageerror', error => errors.push(error.message))
  const fixtures = []
  const cards = admin.locator('.product-order-grid > li[data-product-id]')
  const card = id => admin.locator(`.product-order-grid > li[data-product-id="${id}"]`)
  async function checkGrid(expected) {
    await admin.waitForFunction(ids => {
      const shown = Array.from(document.querySelectorAll('.product-order-grid > li[data-product-id]'), el => Number(el.dataset.productId))
      return ids.length === shown.length && ids.every((id, i) => shown[i] === id)
    }, expected)
    const positions = await cards.locator('.product-order-position').allTextContents()
    assert.deepEqual(positions.map(value => Number(value.match(/\d+/)?.[0])), expected.map((_, i) => i))
  }
  async function mutate(method, path, data) {
    const response = await admin.request[method](base + path, { headers, data })
    assert.equal(response.status(), 200, await response.text())
    return response.json()
  }
  async function setActive(id, active) {
    const products = await (await admin.request.get(base + productsPath)).json()
    const { id: productId, ...product } = products.find(p => p.id === id)
    return mutate('put', productsPath + '/' + productId, { ...product, active })
  }
  const waitSave = () => admin.waitForResponse(r => r.url() === base + orderPath && r.request().method() === 'PUT')
  async function publicOrder(expected) {
    const catalog = await (await shop.request.get(base + '/api/products')).json()
    assert.deepEqual(catalog.map(p => p.id), expected)
    assert.deepEqual(catalog.map(p => p.position), expected.map((_, i) => i))
    await shop.goto(base)
    const links = shop.locator('.product-grid .product-card h3 a[id^="product-link-"]')
    await links.first().waitFor()
    assert.deepEqual(await links.evaluateAll(nodes => nodes.map(n => Number(new URL(n.href).searchParams.get('product')))), expected)
  }
  try {
    await loginAdministrator(admin, base, process.env.TEST_ADMIN_EMAIL || 'admin@example.test', adminTestPassword())
    const original = (await (await shop.request.get(base + '/api/products')).json()).map(p => p.id)
    const stamp = Date.now()
    for (let i = 0; i < 6; i++) {
      const product = await mutate('post', productsPath, { name: `Řazení ${stamp} / ${i}`, price_cents: 5200 + i, active: true })
      fixtures.push(product.id)
      assert.equal(product.position, original.length + i)
    }
    const initial = [...original, ...fixtures]
    await admin.getByRole('link', { name: 'Zboží a ceny', exact: true }).click()
    await admin.getByRole('link', { name: 'Pořadí zboží', exact: true }).click()
    await checkGrid(initial)

    // Move from another row into the top-left slot. Hold the request so the
    // optimistic order can be checked before PostgreSQL confirms it.
    const bottom = await cards.last().boundingBox()
    const top = await cards.first().boundingBox()
    assert.ok(bottom.y > top.y, 'Drag crosses grid rows')
    const afterDrag = moved(initial, initial.length - 1, 0)
    let release
    const gate = new Promise(resolve => { release = resolve })
    await admin.route('**' + orderPath, async route => { await gate; await route.continue() }, { times: 1 })
    const saved = waitSave()
    try {
      await cards.last().dragTo(cards.first())
      await checkGrid(afterDrag)
    } finally { release() }
    assert.equal((await saved).status(), 200)
    await admin.reload()
    await checkGrid(afterDrag)
    await publicOrder(afterDrag)

    // A concurrent save must win over the now-stale browser.
    const concurrent = moved(afterDrag, afterDrag.indexOf(fixtures[2]), 0)
    await mutate('put', orderPath, { previous_ids: afterDrag, product_ids: concurrent })
    const conflict = waitSave()
    await cards.first().getByRole('button', { name: /Posunout později/ }).click()
    assert.equal((await conflict).status(), 409)
    await checkGrid(concurrent)

    // Drop the reply after the server commits. The admin grid must reconcile
    // with the saved order and remain usable without manual reload.
    const recovered = moved(concurrent, 0, 1)
    await admin.route('**' + orderPath, async route => {
      assert.equal((await route.fetch()).status(), 200)
      await route.abort()
    }, { times: 1 })
    const refreshed = admin.waitForResponse(r => r.url() === base + productsPath && r.request().method() === 'GET')
    await cards.first().getByRole('button', { name: /Posunout později/ }).press('Enter')
    await refreshed
    await checkGrid(recovered)

    await admin.setViewportSize({ width: 390, height: 844 })
    const first = cards.nth(0).locator('.product-order-handle')
    const next = cards.nth(1).locator('.product-order-handle')
    await first.scrollIntoViewIfNeeded()
    const start = await first.boundingBox()
    const end = await next.boundingBox()
    const cdp = await admin.context().newCDPSession(admin)
    const touched = waitSave()
    for (const [type, box] of [['touchStart', start], ['touchMove', end], ['touchEnd', null]]) {
      const points = box ? [{ x: box.x + box.width / 2, y: box.y + box.height / 2 }] : []
      await cdp.send('Input.dispatchTouchEvent', { type, touchPoints: points })
    }
    await cdp.detach()
    assert.equal((await touched).status(), 200)
    await checkGrid(concurrent)
    assert.ok(await admin.evaluate(() => document.documentElement.scrollWidth <= innerWidth))
    const removed = fixtures[2]
    await setActive(removed, false)
    const compacted = concurrent.filter(id => id !== removed)
    await admin.reload()
    await checkGrid(compacted)
    assert.equal(await card(removed).count(), 0)
    await publicOrder(compacted)
    await setActive(removed, true)
    await admin.reload()
    await checkGrid([...compacted, removed])
    await publicOrder([...compacted, removed])
    assert.deepEqual(errors, [])
    console.log('Catalog order passed: append, cross-row drag to zero, instant feedback, persistence, storefront, conflicts, lost response, keyboard, touch, archive and reactivation.')
  } finally {
    try {
      for (const id of fixtures) await setActive(id, false)
    } finally { await browser.close() }
  }
}

main().catch(error => { console.error(error); process.exitCode = 1 })
