// Run against a local Brunch server. Only this browser sees the gallery fixtures.
const assert = require('node:assert/strict')
const { chromium } = require('playwright')

const base = process.env.TEST_BASE_URL || process.env.BRUNCH_TEST_URL || 'http://127.0.0.1:3100'
assert(['localhost', '127.0.0.1'].includes(new URL(base).hostname))
const photos = ['/images/brunch-spread.webp', '/images/snack-atlas.webp']

async function checkPhotoStyles(surface, label) {
  const styles = await surface.locator('.photo-frame img.catalog-photo').evaluateAll(images => images.map(image => ({
    background: getComputedStyle(image.closest('.photo-frame')).backgroundColor,
    blend: getComputedStyle(image).mixBlendMode
  })))
  assert(styles.length > 0, `Missing photo in ${label}`)
  for (const style of styles) {
    assert.deepEqual(style, { background: 'rgb(255, 255, 255)', blend: 'normal' }, `Original photo colors in ${label}`)
  }
}

async function checkLayout(page) {
  for (const width of [1920, 1440, 1280, 1024, 768, 390, 360, 320]) {
    await page.setViewportSize({ width, height: 900 })
    const row = await page.locator('.product-grid').evaluate(grid => {
      const top = node => node.getBoundingClientRect().top
      return [...grid.querySelectorAll('.product-card')]
        .filter((node, _, nodes) => Math.abs(top(node) - top(nodes[0])) < 1)
        .map(node => [top(node.querySelector('.product-price')), top(node.querySelector('.add-button'))])
    })
    assert.equal(row.length, width > 1024 ? 3 : width >= 700 ? 2 : 1, `Columns at ${width}px`)
    for (const [price, button] of row) {
      assert(Math.abs(price - row[0][0]) <= 1, `Aligned prices at ${width}px`)
      assert(Math.abs(button - row[0][1]) <= 1, `Aligned buttons at ${width}px`)
    }
    assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `Overflow at ${width}px`)
  }
}

async function swipe(session, photo, dx, dy) {
  const box = await photo.boundingBox()
  const x = box.x + box.width / 2
  const y = box.y + box.height / 2
  for (let i = 0; i <= 6; i++) {
    await session.send('Input.dispatchTouchEvent', {
      type: i ? 'touchMove' : 'touchStart',
      touchPoints: [{ x: x + dx * i / 6, y: y + dy * i / 6 }]
    })
  }
  await session.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] })
}

async function main() {
  const browser = await chromium.launch({ headless: true })
  try {
    const page = await browser.newPage({ hasTouch: true, locale: 'cs-CZ' })
    const errors = []
    page.on('pageerror', error => errors.push(error.message))
    page.on('console', message => {
      if (message.type() !== 'error') return
      if (message.location().url.endsWith('/api/auth/me') && message.text().includes('401')) return
      errors.push(message.text())
    })
    const catalog = await (await page.request.get(new URL('/api/products', base).href)).json()
    assert(catalog.length >= 3, 'Seed the local database with at least three products')
    const note = 'Ručně <b>pečeme</b> & plníme.'
    const products = catalog.slice(0, 3).map((product, index) => ({
      ...product, image: photos[0], images: index === 2 ? photos.slice(0, 1) : photos,
      craft_note: [note, 'ř'.repeat(120), '  '][index],
      variants: index === 0 ? ['Šunka', 'Sýr'] : [], minimum_quantity: index === 0 ? 3 : 1,
      stock: 5, banquet: false, price_cents: 3250
    }))
    await page.route('**/api/products', route => route.fulfill({ json: products }))
    await page.route('**/api/settings', async route => {
      const settings = await (await route.fetch()).json()
      await route.fulfill({ json: { ...settings, delivery_fee_cents: 4900, free_delivery_from_cents: null } })
    })
    await page.goto(base)
    const cards = page.locator('#client-content .product-card')
    const card = cards.first()
    const photo = card.locator('.product-photo')
    const dialog = page.locator('.product-dialog')
    const viewer = page.locator('.photo-viewer[open]')
    await card.waitFor()
    const decline = page.getByRole('button', { name: 'Odmítnout', exact: true })
    if (await decline.isVisible()) await decline.click()
    await page.evaluate(() => document.fonts.ready)
    assert.equal(await card.locator('.craft-note').innerText(), note)
    assert.equal(await card.locator('.craft-note b').count(), 0)
    assert.equal(await cards.nth(2).locator('.craft-note').count(), 0)
    const backgrounds = await page.locator('#client-content .product-card .craft-note')
      .evaluateAll(nodes => nodes.map(n => getComputedStyle(n, '::before').backgroundImage))
    assert.equal(backgrounds.length, 2)
    assert.match(backgrounds[0], /craft-wheat\.svg/)
    assert.equal(backgrounds[0], backgrounds[1])
    await checkLayout(page)
    assert.equal(await cards.nth(2).locator('.gallery-prev, .gallery-next, .gallery-dots').count(), 0)
    const selected = async (target, index) => {
      await target.locator('.gallery-dots button').nth(index).and(page.locator('[aria-pressed=true]')).waitFor()
      assert.equal(await target.locator('.product-photo img.catalog-photo').getAttribute('src'), photos[index])
    }

    await page.setViewportSize({ width: 1440, height: 900 })
    await checkPhotoStyles(cards, 'product cards')
    const single = cards.nth(2).locator('.product-photo')
    await single.evaluate(node => node.scrollIntoView({ block: 'center', behavior: 'instant' }))
    const frame = await single.boundingBox()
    await page.mouse.move(frame.x + 150, frame.y + 100)
    await page.mouse.down()
    await page.mouse.move(frame.x + 45, frame.y + 100, { steps: 4 })
    await page.mouse.move(frame.x + 150, frame.y + 100, { steps: 4 })
    await page.mouse.up()
    assert(!await dialog.isVisible(), 'A drag back to the start must not open even a single photo')
    await card.locator('.gallery-prev').click()
    await selected(card, 1)
    await selected(cards.nth(1), 0)
    await card.locator('.gallery-next').click()
    await selected(card, 0)
    await photo.press('ArrowRight')
    await selected(card, 1)
    await photo.press('ArrowLeft')
    await selected(card, 0)
    await photo.evaluate(node => node.scrollIntoView({ block: 'center', behavior: 'instant' }))
    const box = await photo.boundingBox()
    await page.mouse.move(box.x + box.width * 0.7, box.y + box.height / 2)
    await page.mouse.down()
    await page.mouse.move(box.x + box.width * 0.3, box.y + box.height / 2, { steps: 8 })
    await page.mouse.up()
    await selected(card, 1)
    assert(!await dialog.isVisible(), 'Gesture must not open the product')
    await card.locator('.gallery-zoom').click()
    await viewer.waitFor()
    const fullPhoto = viewer.locator('.catalog-photo')
    assert.equal(await fullPhoto.getAttribute('src'), photos[1])
    await checkPhotoStyles(viewer, 'fullscreen viewer')
    await page.keyboard.press('ArrowRight')
    assert.equal(await fullPhoto.getAttribute('src'), photos[0])
    await viewer.locator('.gallery-prev').click()
    assert.equal(await fullPhoto.getAttribute('src'), photos[1])
    await page.keyboard.press('Escape')
    await viewer.waitFor({ state: 'hidden' })
    assert(!await dialog.isVisible())
    await photo.click()
    await dialog.waitFor()
    assert.equal(await dialog.locator('.craft-note').innerText(), note)
    assert.equal(await dialog.locator('.craft-note b').count(), 0)
    const mainPhoto = dialog.locator('.detail-photo img.catalog-photo')
    assert.equal(await mainPhoto.getAttribute('src'), photos[1])
    await checkPhotoStyles(dialog, 'product detail')
    const thumbnails = dialog.locator('.product-gallery-thumbnails button')
    assert.equal(await thumbnails.count(), 2)
    await thumbnails.first().click()
    assert.equal(await mainPhoto.getAttribute('src'), photos[0])
    await dialog.locator('.gallery-zoom').click()
    await viewer.waitFor()
    await page.keyboard.press('Escape')
    await viewer.waitFor({ state: 'hidden' })
    assert(await dialog.isVisible(), 'Escape from zoom leaves the detail open')
    await dialog.locator('.detail-ingredients summary').click()
    assert(await dialog.locator('.detail-ingredients').evaluate(node => node.open))
    await page.keyboard.press('Escape')
    await dialog.waitFor({ state: 'hidden' })

    await page.setViewportSize({ width: 768, height: 844 })
    await photo.click()
    await dialog.waitFor()
    await mainPhoto.evaluate(image => image.decode())
    assert.equal(await dialog.evaluate(node => node.scrollTop), 0, 'Tablet detail opens at the top')
    await page.keyboard.press('Escape')
    await dialog.waitFor({ state: 'hidden' })
    await page.setViewportSize({ width: 390, height: 844 })
    await photo.evaluate(node => node.scrollIntoView({ block: 'center', behavior: 'instant' }))
    const session = await page.context().newCDPSession(page)
    const start = await photo.locator('img.catalog-photo').getAttribute('src')
    await swipe(session, photo, -105, 4)
    const index = start === photos[0] ? 1 : 0
    await selected(card, index)
    assert(!await dialog.isVisible())
    const before = await page.evaluate(() => scrollY)
    await swipe(session, photo, 4, -120)
    await page.waitForFunction(y => scrollY > y + 30, before)
    await selected(card, index)
    await session.detach()

    await card.locator('.add-button').click()
    await dialog.waitFor()
    assert.equal(await mainPhoto.getAttribute('src'), photos[index])
    assert(await dialog.evaluate(node => node.scrollWidth <= node.clientWidth))
    const purchase = dialog.locator('.detail-purchase')
    const count = purchase.locator('.quantity-control input')
    const controls = purchase.locator('.quantity-control button')
    assert.equal(await count.inputValue(), '3')
    assert(await controls.first().isDisabled())
    await dialog.locator('.variant-selector select').selectOption('Sýr')
    await count.fill('4')
    assert.match(await purchase.locator('.add-button').innerText(), /130 Kč/)
    await controls.last().click()
    assert.equal(await count.inputValue(), '5')
    assert(await controls.last().isDisabled())
    await controls.first().click()
    assert.equal(await page.locator('.header-cart .cart-count').innerText(), '0')
    await purchase.locator('.add-button').click()
    await dialog.waitFor({ state: 'hidden' })
    assert.equal(await card.locator('.quantity-control input').inputValue(), '4')
    await card.locator('.quantity-control button').first().click()
    assert.equal(await card.locator('.quantity-control input').inputValue(), '3')
    await page.locator('.header-cart').click()
    const cart = page.locator('.cart-dialog')
    assert.equal(await cart.locator('.cart-item .variant-selector select').inputValue(), 'Sýr')
    await checkPhotoStyles(cart, 'mobile cart')
    assert.equal(await cart.locator('.cart-item-actions strong').innerText(), '97,50 Kč')
    assert.equal(await cart.locator('.grand-total strong').last().innerText(), '146,50 Kč')
    await page.keyboard.press('Escape')
    await cart.waitFor({ state: 'hidden' })
    await card.locator('.quantity-control button').first().click()
    assert.equal(await card.locator('.add-button').innerText(), 'Vybrat')
    await card.locator('.add-button').click()
    await dialog.waitFor()
    assert.equal(await dialog.locator('select').inputValue(), '')
    assert(await purchase.locator('.add-button').isDisabled())
    assert.deepEqual(errors, [])
    console.log('Passed product grid, gallery, mouse, touch, zoom, detail, variants, stock, minimum and cart totals.')
  } finally {
    await browser.close()
  }
}

main().catch(error => { console.error(error); process.exitCode = 1 })
