'use strict'

// The list owns the gesture so its items can be redrawn after a move.
function enableReordering(list, canMove, move) {
  let source = null
  let pointer = null
  let scrollFrame = 0

  function itemAt(target) {
    const item = target?.closest?.('li')
    return item?.parentElement === list ? item : null
  }
  function markTarget(target) {
    list.querySelector('.drop-target')?.classList.remove('drop-target')
    if (target && target !== source) target.classList.add('drop-target')
  }
  function finish(target) {
    if (!source) return
    const items = Array.from(list.children)
    const from = items.indexOf(source)
    const to = items.indexOf(target)
    source.classList.remove('dragging')
    source.draggable = true
    source = null
    pointer = null
    cancelAnimationFrame(scrollFrame)
    markTarget(null)
    if (canMove() && from >= 0 && to >= 0 && from !== to) move(from, to)
  }
  function pointerTarget() {
    return itemAt(document.elementFromPoint(pointer.x, pointer.y))
  }
  function scrollAtEdge() {
    cancelAnimationFrame(scrollFrame)
    const modal = list.closest('dialog')
    if (!pointer || !list.isConnected || (modal && !modal.open)) return
    const top = modal?.querySelector('.dialog-head').getBoundingClientRect().bottom ?? 0
    const bottom = modal?.getBoundingClientRect().bottom ?? document.documentElement.clientHeight
    const distance = pointer.y < top + 40 ? pointer.y - top - 40 : Math.max(0, pointer.y - bottom + 40)
    if (!distance) return
    const scroller = modal || document.scrollingElement
    const previous = scroller.scrollTop
    scroller.scrollTop += Math.sign(distance) * Math.min(12, Math.ceil(Math.abs(distance) / 3))
    if (scroller.scrollTop !== previous) {
      markTarget(pointerTarget())
      scrollFrame = requestAnimationFrame(scrollAtEdge)
    }
  }

  list.addEventListener('dragstart', event => {
    const item = itemAt(event.target)
    if (!item || pointer || !canMove()) { event.preventDefault(); return }
    source = item
    source.classList.add('dragging')
    event.dataTransfer.effectAllowed = 'move'
    event.dataTransfer.setData('text/plain', String(Array.from(list.children).indexOf(item)))
  })
  list.addEventListener('dragover', event => {
    if (!source || pointer) return
    const target = itemAt(event.target)
    markTarget(target)
    if (!target) return
    event.preventDefault()
    event.dataTransfer.dropEffect = 'move'
  })
  list.addEventListener('dragleave', event => {
    if (!list.contains(event.relatedTarget)) markTarget(null)
  })
  list.addEventListener('drop', event => {
    if (!source || pointer) return
    event.preventDefault()
    finish(itemAt(event.target))
  })
  list.addEventListener('dragend', () => { if (!pointer) finish(null) })

  // Only the image handle captures touch or pen input. The surrounding page can scroll.
  list.addEventListener('pointerdown', event => {
    const handle = event.target.closest('[data-drag-handle]')
    if (event.pointerType === 'mouse' || !event.isPrimary || !handle || !canMove()) return
    event.preventDefault()
    source = itemAt(handle)
    source.draggable = false
    source.classList.add('dragging')
    pointer = { id: event.pointerId, x: event.clientX, y: event.clientY }
    list.setPointerCapture(event.pointerId)
  })
  list.addEventListener('pointermove', event => {
    if (pointer?.id !== event.pointerId) return
    pointer.x = event.clientX
    pointer.y = event.clientY
    markTarget(pointerTarget())
    scrollAtEdge()
  })
  list.addEventListener('pointerup', event => {
    if (pointer?.id === event.pointerId) finish(itemAt(document.elementFromPoint(event.clientX, event.clientY)))
  })
  for (const type of ['pointercancel', 'lostpointercapture']) {
    list.addEventListener(type, event => { if (pointer?.id === event.pointerId) finish(null) })
  }
}
