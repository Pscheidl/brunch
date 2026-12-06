// End-to-end gallery test using a local Brunch server and a disposable database.
const assert = require('node:assert/strict')
const path = require('node:path')
const { chromium } = require('playwright')
const { adminTestPassword, loginAdministrator } = require('./admin-test-login.cjs')

async function main() {
  const base = process.env.TEST_BASE_URL || 'http://127.0.0.1:3100'
  const browser = await chromium.launch({ args: ['--no-sandbox'] })
  const admin = await browser.newPage({ viewport: { width: 1280, height: 900 }, hasTouch: true })
  const shopper = await browser.newPage({ viewport: { width: 390, height: 844 } })
  const errors = []
  for (const page of [admin, shopper]) page.on('pageerror', error => errors.push(error.message))
  const name = `Test galerie ${Date.now()}`
  const items = admin.locator('.product-gallery-list > li')
  const edit = () => admin.getByRole('row').filter({ hasText: name }).getByRole('button', { name: 'Upravit', exact: true }).click()
  const save = async method => {
    const response = admin.waitForResponse(r => r.request().method() === method && new URL(r.url()).pathname.startsWith('/api/admin/products'))
    await admin.getByRole('button', { name: 'Uložit zboží' }).click()
    const result = await response
    assert.equal(result.status(), 200, await result.text())
    await admin.getByRole('dialog').waitFor({ state: 'hidden' })
    return result.json()
  }
  let product
  try {
    await loginAdministrator(admin, base, process.env.TEST_ADMIN_EMAIL || 'admin@example.test', adminTestPassword())
    await admin.getByRole('link', { name: 'Zboží a ceny' }).click()
    await admin.getByRole('button', { name: '+ Přidat zboží' }).click()
    await admin.getByLabel('Název', { exact: true }).fill(name)
    await admin.getByLabel('Cena v Kč', { exact: true }).fill('50')
    const files = ['brunch-spread.webp', 'snack-atlas.webp', 'brunch-spread.png']
    await admin.locator('input[type=file]').setInputFiles(files.map(file => path.resolve('public/images', file)))
    await items.nth(2).waitFor()
    product = await save('POST')
    const [first, second, third] = product.images
    assert.equal(new Set(product.images).size, 3)
    assert.equal(product.image, first)
    for (const url of product.images) {
      assert.match(url, /^\/api\/images\//)
      assert.equal((await shopper.request.get(new URL(url, base).href)).status(), 200)
    }

    await edit()
    await items.nth(2).dragTo(items.nth(0))
    await items.nth(1).getByRole('button', { name: /Odebrat/ }).click()
    product = await save('PUT')
    assert.deepEqual(product.images, [third, second])
    assert.equal(product.image, third)
    await admin.reload()
    await edit()
    assert.deepEqual(await items.locator('img').evaluateAll(nodes => nodes.map(img => img.getAttribute('src'))), [third, second])
    await items.nth(0).getByRole('button', { name: /Odebrat/ }).click()
    await admin.getByRole('button', { name: 'Zrušit', exact: true }).click()

    await shopper.goto(base)
    const card = shopper.locator('.product-card').filter({ hasText: name })
    await card.waitFor()
    assert.equal(await card.locator('.product-photo img').getAttribute('src'), third)
    await card.locator('.product-detail-link').click()
    const thumbs = shopper.locator('.product-gallery-thumbnails button')
    const mainPhoto = shopper.locator('.product-dialog .detail-photo img.catalog-photo')
    await mainPhoto.waitFor()
    assert.equal(await mainPhoto.getAttribute('src'), third)
    assert.equal(await thumbs.count(), 2)
    await thumbs.nth(1).click()
    assert.equal(await mainPhoto.getAttribute('src'), second)
    assert.equal(await thumbs.nth(1).getAttribute('aria-pressed'), 'true')

    await edit()
    await items.nth(1).getByRole('button', { name: /Posunout dříve/ }).press('Enter')
    product = await save('PUT')
    assert.deepEqual(product.images, [second, third])
    await admin.setViewportSize({ width: 390, height: 844 })
    await edit()
    const handle = items.nth(1).locator('.gallery-drag-handle')
    await handle.scrollIntoViewIfNeeded()
    const start = await handle.boundingBox()
    const end = await items.first().locator('.gallery-drag-handle').boundingBox()
    const touch = await admin.context().newCDPSession(admin)
    for (const [type, box] of [['touchStart', start], ['touchMove', end], ['touchEnd', null]]) {
      const points = box ? [{ x: box.x + box.width / 2, y: box.y + box.height / 2 }] : []
      await touch.send('Input.dispatchTouchEvent', { type, touchPoints: points })
    }
    await touch.detach()
    product = await save('PUT')
    assert.deepEqual(product.images, [third, second], 'Dragging a photo on a touch screen updates its position')
    await edit()
    await items.first().getByRole('button', { name: /Odebrat/ }).click()
    await items.first().getByRole('button', { name: /Odebrat/ }).click()
    product = await save('PUT')
    assert.deepEqual(product.images, [])
    assert.equal(product.image, '')
    const catalog = await (await shopper.request.get(`${base}/api/products`)).json()
    assert.deepEqual(catalog.find(item => item.id === product.id).images, [])
    assert.deepEqual(errors, [])
    console.log('Product gallery passed: upload, mouse and touch drag, keyboard order, remove, save, reopen, cancel, storefront cover, mobile photo selection and empty gallery.')
  } finally {
    try {
      if (product) {
        const { id, ...fields } = product
        const result = await admin.request.put(`${base}/api/admin/products/${id}`, {
          headers: { 'X-Brunch-Request': '1' }, data: { ...fields, active: false }
        })
        assert.equal(result.status(), 200, 'Archive the fixture product')
      }
    } finally { await browser.close() }
  }
}

main().catch(error => { console.error(error); process.exitCode = 1 })
