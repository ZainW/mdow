import type { ReactNode } from 'react'
import { cn } from '~/lib/utils'

interface IntroSectionProps {
  children: ReactNode
  className?: string
  delay?: 0 | 1
}

export function IntroSection({ children, className, delay = 0 }: IntroSectionProps) {
  return (
    <div className={cn('intro-animate', delay === 1 && 'intro-animate-delay-1', className)}>
      {children}
    </div>
  )
}
