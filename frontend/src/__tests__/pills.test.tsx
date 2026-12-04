import { describe, expect, it } from 'vitest'
import { Pill } from '../components/ui'
import { renderStatic } from './render'

describe('pills', () => {
  it('tones', () => {
    expect(
      renderStatic(
        <>
          {(['neutral', 'changed', 'added', 'removed', 'info', 'accent'] as const).map((tone) => (
            <Pill key={tone} tone={tone}>
              {tone}
            </Pill>
          ))}
        </>,
      ),
    ).toMatchSnapshot()
  })
})
