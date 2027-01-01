// TypeScript declarations for `bevy_ui_js` (`bevy/ui` & `bevy/ui/jsx-runtime`).
declare module "bevy/ui" {
  export type Accessor<T> = () => T;
  export type MaybeReactive<T> = T | Accessor<T>;

  export interface Signal<T> extends Accessor<T> {
    peek(): T;
    set(value: T): void;
    update(fn: (prev: T) => T): void;
  }

  export interface Memo<T> extends Accessor<T> {
    peek(): T;
  }

  export function signal<T>(initial: T): Signal<T>;
  export function memo<T>(fn: () => T): Memo<T>;
  export function effect(fn: () => void): () => void;
  export function batch<T>(fn: () => T): T;
  export function untrack<T>(fn: () => T): T;
  export function onCleanup(fn: () => void): void;
  /** Runs `fn`. The effects, memos and cleanups that it starts end when `dispose` is called. */
  export function createRoot<T>(fn: (dispose: () => void) => T): T;
  /**
   * Shows a view in the entity of this script, or in `entity`, such as `"42v1"`, after all that is
   * already there. It ends when the entity is despawned, or together with the plugin or view that
   * calls this.
   */
  export function mount(root: () => UiElement, entity?: string): void;

  export type UiLength = number | string;
  export type UiEdges =
    | UiLength
    | { top?: UiLength; right?: UiLength; bottom?: UiLength; left?: UiLength };
  export type UiOverflow = "visible" | "clip" | "hidden" | "scroll" | "auto";

  export interface UiStyle {
    display?: "flex" | "grid" | "block" | "none";
    hidden?: boolean;
    position?: "relative" | "absolute";
    inset?: UiEdges;
    top?: UiLength;
    right?: UiLength;
    bottom?: UiLength;
    left?: UiLength;
    zIndex?: number;
    overflow?: UiOverflow;
    overflowX?: UiOverflow;
    overflowY?: UiOverflow;
    gridColumns?: number;
    flexDirection?: "row" | "column" | "row-reverse" | "column-reverse";
    flexWrap?: boolean;
    flexGrow?: number;
    flexShrink?: number;
    alignItems?: "start" | "center" | "end" | "stretch" | "baseline";
    alignSelf?: "start" | "center" | "end" | "stretch" | "baseline";
    justifyContent?: "start" | "center" | "end" | "space-between" | "space-around" | "space-evenly";
    gap?: UiLength;
    rowGap?: UiLength;
    columnGap?: UiLength;
    width?: UiLength;
    height?: UiLength;
    minWidth?: UiLength;
    minHeight?: UiLength;
    maxWidth?: UiLength;
    maxHeight?: UiLength;
    padding?: UiEdges;
    paddingX?: UiLength;
    paddingY?: UiLength;
    paddingTop?: UiLength;
    paddingRight?: UiLength;
    paddingBottom?: UiLength;
    paddingLeft?: UiLength;
    margin?: UiEdges;
    marginX?: UiLength;
    marginY?: UiLength;
    marginTop?: UiLength;
    marginRight?: UiLength;
    marginBottom?: UiLength;
    marginLeft?: UiLength;
    borderWidth?: UiEdges;
    borderTopWidth?: UiLength;
    borderRightWidth?: UiLength;
    borderBottomWidth?: UiLength;
    borderLeftWidth?: UiLength;
    borderRadius?: number;
    backgroundColor?: string;
    borderColor?: string;
    color?: string;
    fontSize?: number;
    fontWeight?: number;
    fontStyle?: "normal" | "italic";
    textAlign?: "left" | "center" | "right" | "justify";
    wordBreak?: "normal" | "break-word" | "break-all";
    whiteSpace?: "normal" | "nowrap";
  }

  export type UiChild =
    | UiElement
    | string
    | number
    | boolean
    | null
    | undefined
    // An `Accessor<UiChild>` would refer to itself, which TypeScript turns into `any`.
    | (() => UiChild)
    | UiChild[];

  export interface UiElement {
    readonly __uiElement: true;
  }

  export interface BaseProps<Handle = ViewHandle> {
    /**
     * Tailwind classes. Colors can have a name from the resource `Theme`, such as in
     * `"text-primary"`. Those that start with `dark:` only count on a dark screen, such as in
     * `"text-zinc-900 dark:text-zinc-100"`. The log has a warning about each unknown class.
     */
    className?: MaybeReactive<string>;
    style?: MaybeReactive<UiStyle>;
    children?: UiChild;
    /** Runs once, with what controls this view. */
    ref?: (handle: Handle) => void;
  }

  export interface ViewHandle {
    /** Scrolls the views around this one, only as far as it takes to see it. */
    scrollIntoView(): void;
  }

  export interface ButtonProps extends BaseProps {
    disabled?: MaybeReactive<boolean>;
    onPress?: () => void;
  }

  export interface EmbedProps {
    /** The entity, such as `"42v1"`. */
    entity: string;
  }

  export interface InputProps {
    className?: MaybeReactive<string>;
    style?: MaybeReactive<UiStyle>;
    /**
     * Replaces the text of the field whenever it changes. Keep it up to date with `onChange`, such
     * as with `value={text} onChange={text.set}`.
     */
    value?: MaybeReactive<string>;
    /** Shown while the field is empty. */
    placeholder?: MaybeReactive<string>;
    /** Sends all keys to the field from the start. */
    autoFocus?: boolean;
    disabled?: MaybeReactive<boolean>;
    /** Runs when the user changes the text. */
    onChange?: (value: string) => void;
    /** Runs when the user presses enter. */
    onSubmit?: (value: string) => void;
  }

  export interface TextAreaProps extends InputProps {
    /** The field is as high as its text, up to so many lines. After that, it scrolls. */
    maxLines?: MaybeReactive<number>;
  }

  export interface ScrollProps extends BaseProps<ScrollHandle> {
    /** Starts at the end, and follows it as the content grows until the user scrolls up. */
    stickToEnd?: boolean;
  }

  export interface ScrollHandle extends ViewHandle {
    /** Shows the end of the content. With `stickToEnd`, the view follows it again. */
    scrollToEnd(): void;
  }

  export interface CheckboxProps extends BaseProps {
    checked?: MaybeReactive<boolean>;
    disabled?: MaybeReactive<boolean>;
    onChange?: (checked: boolean) => void;
  }

  export interface SliderProps extends BaseProps {
    min?: MaybeReactive<number>;
    max?: MaybeReactive<number>;
    step?: MaybeReactive<number>;
    value?: MaybeReactive<number>;
    disabled?: MaybeReactive<boolean>;
    onChange?: (value: number) => void;
  }

  export function View(props: BaseProps): UiElement;
  /**
   * Shows text. A `Text` inside it is a part with a color and a font of its own, such as in
   * `<Text>Press <Text className="font-bold">enter</Text></Text>`. What it does not set stays the same.
   */
  export function Text(props: BaseProps): UiElement;
  /**
   * Shows an entity that other code fills, such as a script that mounts a view into it. The entity
   * belongs to this element from then on, and is despawned together with it.
   */
  export function Embed(props: EmbedProps): UiElement;
  export function Scroll(props: ScrollProps): UiElement;
  export function Button(props: ButtonProps): UiElement;
  /** A text field with a single line. */
  export function Input(props: InputProps): UiElement;
  /** A text field for several lines. Enter with shift, ctrl or alt held starts a new one. */
  export function TextArea(props: TextAreaProps): UiElement;
  export function Checkbox(props: CheckboxProps): UiElement;
  export function Slider(props: SliderProps): UiElement;
  export function SliderThumb(props: BaseProps): UiElement;
  export function Show<T = unknown>(props: {
    when: MaybeReactive<T>;
    fallback?: UiChild;
    children: UiChild | ((value: NonNullable<T>) => UiChild);
  }): UiElement;

  export interface ForProps<T> {
    each: MaybeReactive<readonly T[]>;
    key?: keyof T | ((item: T, index: number) => unknown);
    children: (item: T, index: number) => UiChild;
  }

  export interface ListProps {
    /** How many items there are. New ones come at the end. */
    count: MaybeReactive<number>;
    /** Returns the view of an item. Only its index is known, so this is the place to read the item. */
    children: (index: number) => UiChild;
    /**
     * Runs when other items get views, with the index of the first one and the one after the last.
     * This is the place to load items before the user gets there.
     */
    onShow?: (start: number, end: number) => void;
    /** Runs when another part of the list is visible. */
    onScroll?: (place: ListPlace) => void;
    /** Runs once, before the list is laid out. */
    ref?: (handle: ListHandle) => void;
  }

  /** What is at the top of the `Scroll` around a list. */
  export interface ListPlace {
    /** The first visible item, or the number of items if something after them is at the top. */
    index: number;
    /** Whether the visible part starts at the top of this item. */
    isAtStart: boolean;
    /** Whether the `Scroll` is at its end. */
    isAtEnd: boolean;
  }

  export interface ListHandle {
    /** Puts an item at the top of the `Scroll` around the list, as far as the content allows. */
    scrollToItem(index: number): void;
  }

  /** Shows one view for each item. */
  export function For<T>(props: ForProps<T>): UiElement;
  /**
   * Shows any number of items in a `Scroll`, one below the other. Only the items that can be seen,
   * and those close to them, have views. An item that comes back gets a new view, so what should
   * not get lost has to be outside of it.
   */
  export function List(props: ListProps): UiElement;
  export function Fragment(props: { children?: UiChild }): UiElement;
}

declare module "bevy/ui/jsx-runtime" {
  import type { UiElement } from "bevy/ui";
  export { Fragment } from "bevy/ui";
  export function jsx(type: unknown, props: Record<string, unknown>, key?: unknown): UiElement;
  export function jsxs(type: unknown, props: Record<string, unknown>, key?: unknown): UiElement;
}
