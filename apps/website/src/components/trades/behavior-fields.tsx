import { useId } from 'react'
import { fieldLabelClass } from '@/components/trades/form-styles'
import { MARKET_REGIMES, type MarketRegime } from '@/lib/client/trades/trades-model'

/** Buttons where one can be picked; picking it again clears it, because every field is optional. */
export function Toggles<T extends string>({
  labelledBy,
  value,
  options,
  onChange,
}: {
  labelledBy: string
  value: T | null
  options: Array<{ value: T; label: string }>
  onChange: (value: T | null) => void
}) {
  return (
    <div
      role="group"
      aria-labelledby={labelledBy}
      className="flex w-fit max-w-full flex-wrap rounded-lg bg-muted/70 p-0.5 dark:bg-white/8"
    >
      {options.map((option) => (
        <button
          key={String(option.value)}
          type="button"
          aria-pressed={value === option.value}
          onClick={() => onChange(value === option.value ? null : option.value)}
          className="flex h-8 min-w-9 items-center justify-center rounded-md px-2.5 text-[13px] max-sm:px-2 max-sm:text-xs text-muted-foreground tabular-nums outline-none hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/50 disabled:pointer-events-none disabled:opacity-50 aria-pressed:bg-background aria-pressed:font-medium aria-pressed:text-foreground aria-pressed:shadow-xs dark:aria-pressed:bg-white/12"
        >
          {option.label}
        </button>
      ))}
    </div>
  )
}

export function MarketField({
  value,
  onChange,
}: {
  value: MarketRegime | null
  onChange: (market: MarketRegime | null) => void
}) {
  const id = useId()
  return (
    <div className="flex flex-col gap-1.5">
      <span id={id} className={fieldLabelClass}>
        Market
      </span>
      <Toggles labelledBy={id} value={value} options={MARKET_REGIMES} onChange={onChange} />
    </div>
  )
}
