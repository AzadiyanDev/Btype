import type {
  ButtonHTMLAttributes,
  CSSProperties,
  InputHTMLAttributes,
  ReactNode,
  SelectHTMLAttributes,
} from 'react';
import { ChevronDown } from 'lucide-react';
import { cn } from './cn';

/* ============================================================================
   Button (shadcn-disciplined semantic variants, strict 4px rhythm, 8px radius)
   ============================================================================ */

export type ButtonVariant = 'primary' | 'secondary' | 'ghost' | 'destructive';
export type ButtonSize = 'sm' | 'md' | 'icon';

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: ButtonVariant;
  size?: ButtonSize;
}

const BUTTON_VARIANTS: Record<ButtonVariant, string> = {
  primary:
    'bg-accent text-accent-contrast border border-transparent hover:bg-accent-hover active:scale-[0.98]',
  secondary:
    'bg-raised text-fg border border-hairline hover:border-strong hover:bg-elevated active:scale-[0.98]',
  ghost:
    'bg-transparent text-fg-secondary border border-transparent hover:bg-raised hover:text-fg active:scale-[0.98]',
  destructive:
    'bg-transparent text-danger border border-hairline hover:border-danger/50 hover:bg-danger/10 active:scale-[0.98]',
};

const BUTTON_SIZES: Record<ButtonSize, string> = {
  sm: 'h-8 px-3 text-[13px] gap-1.5 rounded-lg',
  md: 'h-9 px-4 text-[13px] gap-2 rounded-lg',
  icon: 'size-8 p-0 rounded-lg justify-center',
};

export function Button({
  variant = 'secondary',
  size = 'sm',
  className,
  type = 'button',
  ...props
}: ButtonProps) {
  return (
    <button
      type={type}
      className={cn(
        'inline-flex shrink-0 items-center justify-center whitespace-nowrap font-medium transition-[background-color,border-color,color,transform] duration-150 ease-[cubic-bezier(0.22,1,0.36,1)] disabled:pointer-events-none disabled:opacity-40 cursor-pointer',
        BUTTON_VARIANTS[variant],
        BUTTON_SIZES[size],
        className,
      )}
      {...props}
    />
  );
}

/* ============================================================================
   Switch (accessible role="switch", RTL-safe thumb alignment, zero magic px)
   ============================================================================ */

export interface SwitchProps {
  checked: boolean;
  onCheckedChange: (checked: boolean) => void;
  disabled?: boolean;
  'aria-label'?: string;
}

export function Switch({
  checked,
  onCheckedChange,
  disabled = false,
  'aria-label': ariaLabel,
}: SwitchProps) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={ariaLabel}
      disabled={disabled}
      onClick={() => onCheckedChange(!checked)}
      className={cn(
        'relative inline-flex h-6 w-11 shrink-0 cursor-pointer items-center rounded-full border p-0.5 transition-[background-color,border-color] duration-150 ease-[cubic-bezier(0.22,1,0.36,1)] disabled:cursor-not-allowed disabled:opacity-40',
        checked
          ? 'border-transparent [background:var(--switch-on-bg)]'
          : 'border-strong [background:var(--switch-off-bg)]',
      )}
    >
      <span
        className={cn(
          'pointer-events-none block size-5 rounded-full shadow-xs transition-[transform,background-color] duration-150 ease-[cubic-bezier(0.22,1,0.36,1)]',
          checked
            ? 'translate-x-5 rtl:-translate-x-5 [background:var(--switch-on-thumb)]'
            : 'translate-x-0 [background:var(--switch-off-thumb)]',
        )}
      />
    </button>
  );
}

/* ============================================================================
   SegmentedControl (ToggleGroup pattern for 2–5 options)
   ============================================================================ */

export interface SegmentOption<T extends string | number> {
  value: T;
  label: string;
}

export interface SegmentedControlProps<T extends string | number> {
  value: T;
  options: ReadonlyArray<SegmentOption<T>>;
  onChange: (value: T) => void;
  size?: 'sm' | 'md';
  'aria-label'?: string;
  className?: string;
}

export function SegmentedControl<T extends string | number>({
  value,
  options,
  onChange,
  size = 'sm',
  'aria-label': ariaLabel,
  className,
}: SegmentedControlProps<T>) {
  return (
    <div
      role="radiogroup"
      aria-label={ariaLabel}
      className={cn(
        'inline-flex shrink-0 items-center rounded-lg border border-hairline bg-canvas p-0.5',
        className,
      )}
    >
      {options.map((opt) => {
        const active = opt.value === value;
        return (
          <button
            key={String(opt.value)}
            type="button"
            role="radio"
            aria-checked={active}
            onClick={() => onChange(opt.value)}
            className={cn(
              'whitespace-nowrap rounded-md font-medium transition-[background-color,color] duration-150 ease-[cubic-bezier(0.22,1,0.36,1)] cursor-pointer',
              size === 'sm' ? 'h-7 px-2.5 text-[12px]' : 'h-8 px-3 text-[13px]',
              active
                ? 'bg-raised text-fg shadow-2xs'
                : 'text-fg-muted hover:text-fg-secondary',
            )}
          >
            {opt.label}
          </button>
        );
      })}
    </div>
  );
}

/* ============================================================================
   Select (consistent native select with custom directional chevron)
   ============================================================================ */

export interface SelectProps extends SelectHTMLAttributes<HTMLSelectElement> {
  containerClassName?: string;
}

export function Select({
  className,
  containerClassName,
  children,
  ...props
}: SelectProps) {
  return (
    <div className={cn('relative inline-flex items-center', containerClassName)}>
      <select
        className={cn(
          'h-9 w-full appearance-none rounded-lg border border-hairline bg-canvas ps-3 pe-8 text-[13px] text-fg transition-[border-color] duration-150 hover:border-strong focus:border-accent-border focus:outline-none disabled:opacity-40 cursor-pointer',
          className,
        )}
        {...props}
      >
        {children}
      </select>
      <ChevronDown
        aria-hidden="true"
        className="pointer-events-none absolute end-2.5 size-4 text-fg-muted"
        strokeWidth={1.6}
      />
    </div>
  );
}

/* ============================================================================
   Input (clean hairline text input)
   ============================================================================ */

export function TextInput({
  className,
  ...props
}: InputHTMLAttributes<HTMLInputElement>) {
  return (
    <input
      className={cn(
        'h-9 w-full rounded-lg border border-hairline bg-canvas px-3 text-[13px] text-fg placeholder:text-fg-muted transition-[border-color] duration-150 hover:border-strong focus:border-accent-border focus:outline-none disabled:opacity-40',
        className,
      )}
      {...props}
    />
  );
}

/* ============================================================================
   RangeSlider (precision calibration slider with active filled track)
   ============================================================================ */

export interface RangeSliderProps
  extends Omit<InputHTMLAttributes<HTMLInputElement>, 'type' | 'value'> {
  min: number;
  max: number;
  step?: number;
  value: number;
}

export function RangeSlider({
  min,
  max,
  step,
  value,
  className,
  style,
  ...props
}: RangeSliderProps) {
  const span = Math.max(1e-6, max - min);
  const pct = Math.max(0, Math.min(100, ((value - min) / span) * 100));
  const mergedStyle = {
    ...style,
    '--slider-pct': `${pct.toFixed(2)}%`,
  } as CSSProperties;

  return (
    <input
      type="range"
      min={min}
      max={max}
      step={step}
      value={value}
      style={mergedStyle}
      className={cn('vtot-slider', className)}
      {...props}
    />
  );
}

/* ============================================================================
   Kbd (crisp shortcut keycap, always LTR isolated)
   ============================================================================ */

export function Kbd({
  children,
  variant = 'default',
  className,
}: {
  children: ReactNode;
  variant?: 'default' | 'onAccent';
  className?: string;
}) {
  const isAscii =
    typeof children === 'string' ? /^[\x20-\x7E]+$/.test(children) : true;
  return (
    <kbd
      dir={isAscii ? 'ltr' : 'auto'}
      className={cn(
        'inline-flex h-5 shrink-0 items-center rounded-md border px-1.5 text-[11px] font-medium',
        isAscii && 'font-mono-tech',
        variant === 'onAccent'
          ? 'border-white/30 bg-black/25 text-white'
          : 'border-hairline bg-raised text-fg-secondary',
        className,
      )}
    >
      {children}
    </kbd>
  );
}

/* ============================================================================
   SettingGroup & SettingRow (flat hairline-divided rows, ZERO nested cards)
   ============================================================================ */

export function SettingGroup({
  title,
  action,
  children,
  className,
}: {
  title: string;
  action?: ReactNode;
  children: ReactNode;
  className?: string;
}) {
  return (
    <section className={cn('flex flex-col gap-2', className)}>
      <div className="flex items-center justify-between px-1">
        <h2 className="text-[13px] font-medium text-fg-secondary">{title}</h2>
        {action}
      </div>
      <div className="divide-y divide-hairline overflow-hidden rounded-xl border border-hairline bg-surface">
        {children}
      </div>
    </section>
  );
}

export function SettingRow({
  label,
  description,
  control,
  children,
  className,
}: {
  label: ReactNode;
  description?: ReactNode;
  control?: ReactNode;
  children?: ReactNode;
  className?: string;
}) {
  return (
    <div className={cn('flex flex-col gap-3 px-4 py-3.5', className)}>
      <div className="flex items-center justify-between gap-4">
        <div className="flex min-w-0 flex-1 flex-col gap-0.5">
          <div className="text-[13.5px] font-medium text-fg">{label}</div>
          {description ? (
            <p className="text-[12.5px] leading-relaxed text-fg-muted">
              {description}
            </p>
          ) : null}
        </div>
        {control ? <div className="shrink-0">{control}</div> : null}
      </div>
      {children}
    </div>
  );
}

/* ============================================================================
   PageHeader & EmptyState & Separator
   ============================================================================ */

export function PageHeader({
  title,
  meta,
  actions,
}: {
  title: string;
  meta?: ReactNode;
  actions?: ReactNode;
}) {
  return (
    <header className="flex h-14 shrink-0 items-center justify-between gap-4 border-b border-hairline px-6">
      <div className="flex min-w-0 items-baseline gap-3">
        <h1 className="truncate text-[16px] font-semibold text-fg">{title}</h1>
        {meta ? (
          <span className="shrink-0 text-[12px] text-fg-muted">{meta}</span>
        ) : null}
      </div>
      {actions ? <div className="flex shrink-0 items-center gap-2">{actions}</div> : null}
    </header>
  );
}

export function EmptyState({
  icon,
  title,
  description,
}: {
  icon: ReactNode;
  title: string;
  description?: string;
}) {
  return (
    <div className="flex h-full min-h-48 flex-col items-center justify-center gap-2 px-6 py-8 text-center">
      <div className="text-fg-muted">{icon}</div>
      <p className="text-[14px] font-medium text-fg-secondary">{title}</p>
      {description ? (
        <p className="max-w-sm text-[12.5px] leading-relaxed text-fg-muted">
          {description}
        </p>
      ) : null}
    </div>
  );
}

export function Separator({
  orientation = 'horizontal',
  className,
}: {
  orientation?: 'horizontal' | 'vertical';
  className?: string;
}) {
  return (
    <div
      role="separator"
      aria-orientation={orientation}
      className={cn(
        orientation === 'horizontal'
          ? 'h-px w-full bg-hairline'
          : 'h-4 w-px shrink-0 bg-hairline',
        className,
      )}
    />
  );
}
