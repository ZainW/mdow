import { fireEvent, render } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { DocsSearchDialog } from '../docs-search'

vi.mock('@tanstack/react-router', () => ({ useNavigate: () => vi.fn() }))

describe('DocsSearchDialog', () => {
  it('opens on the shortcut', () => {
    const onOpenChange = vi.fn()
    render(<DocsSearchDialog entries={[]} open={false} onOpenChange={onOpenChange} />)
    fireEvent.keyDown(window, { key: 'k', ctrlKey: true })
    expect(onOpenChange).toHaveBeenCalledWith(true)
  })
})
