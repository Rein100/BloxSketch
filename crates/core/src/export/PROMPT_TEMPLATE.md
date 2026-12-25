# Task: build this design as a Roblox UI

Project: **{{PROJECT}}**
Screens: {{SCREENS}}
{{PREVIEWS}}

`design.json` describes a mobile UI that is already resolved to Roblox values (UDim2, Color3 components, transparencies). Turn it into **Luau code that creates the GUI**. Do not redesign anything and do not recompute geometry.

## Output format

1. One Luau `LocalScript` in a single code block (for `StarterPlayerScripts`). Nothing before the code block.
2. Start with the `new(className, props, parent)` helper from the example below and use it for every instance.
3. Create one `ScreenGui` per entry of `screens`, parented to `Players.LocalPlayer.PlayerGui`. Set `Name` to the screen name and `ResetOnSpawn`, `ZIndexBehavior`, `IgnoreGuiInset` from `screenGui`. The screen's `root` is the top-level Frame that fills the screen.
4. Create children in the order of `children`, parented to the node they belong to.
5. After the code block add at most five bullets: assumptions, or anything in `notes` that you could not honour.

## Mapping rules (apply to every node)

- `class` is the Roblox class to create; `name` is `Name`.
- `anchorPoint` becomes `AnchorPoint = Vector2.new(x, y)`.
- `position` becomes `Position = UDim2.new(xScale, xOffset, yScale, yOffset)`. **A node without `position` is placed by its parent's `UIListLayout`: do not set `Position`.**
- `size` becomes `Size = UDim2.new(...)` the same way. `automaticSize` (`"X"`, `"Y"` or `"XY"`) becomes `AutomaticSize = Enum.AutomaticSize.X` / `.Y` / `.XY`.
- `layoutOrder` becomes `LayoutOrder`, `zIndex` becomes `ZIndex`, `visible: false` becomes `Visible = false`.
- Always set `BorderSizePixel = 0`. On every `TextButton` also set `AutoButtonColor = false`.
- `background` becomes `BackgroundColor3 = Color3.fromRGB(r, g, b)` and `BackgroundTransparency`. It is present on every node.
- `cornerRadius` becomes a child `UICorner` with `CornerRadius = UDim.new(scale, offset)`.
- `stroke` becomes a child `UIStroke` with `Color`, `Thickness`, `Transparency` and `ApplyStrokeMode = Enum.ApplyStrokeMode.Border`. `align` (inside / center / outside) is where the designer wanted the line; mention it in your bullets if your result cannot match it.
- `gradient` becomes a child `UIGradient`: `Rotation = angleDeg`, `Color = ColorSequence.new({ ColorSequenceKeypoint.new(pos, Color3.fromRGB(...)), ... })`, `Transparency = NumberSequence.new({ NumberSequenceKeypoint.new(pos, transparency), ... })`.
- `clipsDescendants: true` becomes `ClipsDescendants = true`.
- `layout` becomes a child `UIListLayout` (`FillDirection`, `Padding`, `HorizontalAlignment`, `VerticalAlignment`, `SortOrder = Enum.SortOrder.LayoutOrder`) plus a `UIPadding` built from `uiPadding` (pixel offsets) when present. If `spaceBetween` is true, also set `HorizontalFlex` (Horizontal lists) or `VerticalFlex` (Vertical lists) to `Enum.UIFlexAlignment.SpaceBetween`.
- `flex: "fill"` adds a child `UIFlexItem` with `FlexMode = Enum.UIFlexMode.Fill`.
- `text` (TextLabel / TextButton): `Text`, `TextSize`, `TextColor3`, `TextTransparency`, `TextXAlignment` and `TextYAlignment` (`Enum.TextXAlignment.Left/Center/Right`, `Enum.TextYAlignment.Top/Center/Bottom`), `TextWrapped = wrapped`, `LineHeight`. Pick the `Enum.Font` closest to `fontFamily` + `fontWeight` (for Gotham: 400 `Gotham`, 500 `GothamMedium`, 700 `GothamBold`, 900 `GothamBlack`) and set `FontFace = Font.fromEnum(Enum.Font.X)`. If `italic` is true and no italic font fits, say so in your bullets.
- `image` (ImageLabel): `Image = "rbxassetid://<assetId>"` when `assetId` is set. When it is null use `"rbxassetid://0"` and add the comment `-- TODO: upload assets/<file>` on that line. `scaleType` becomes `ScaleType = Enum.ScaleType.Stretch` / `.Fit` / `.Crop`; `tint` becomes `ImageColor3`; `transparency` becomes `ImageTransparency`.

All transparencies follow Roblox: 0 is opaque, 1 is invisible.

## Do not

- invent nodes, text, colours, fonts or images that are not in the file;
- change any number: copy them exactly;
- skip a node because it looks redundant.

## Example

Input (one node with one child):

```json
{
  "name": "Card", "class": "Frame",
  "anchorPoint": [0.5, 0.5],
  "position": { "xScale": 0.5, "xOffset": 0, "yScale": 0.5, "yOffset": 0 },
  "size": { "xScale": 0, "xOffset": 320, "yScale": 0, "yOffset": 160 },
  "zIndex": 1,
  "background": { "color": [30, 30, 46], "transparency": 0 },
  "cornerRadius": { "scale": 0, "offset": 16 },
  "layout": {
    "fillDirection": "Vertical",
    "padding": { "scale": 0, "offset": 8 },
    "horizontalAlignment": "Center", "verticalAlignment": "Center",
    "spaceBetween": false,
    "uiPadding": { "left": 16, "top": 16, "right": 16, "bottom": 16 }
  },
  "children": [
    {
      "name": "Title", "class": "TextLabel",
      "anchorPoint": [0, 0],
      "size": { "xScale": 1, "xOffset": 0, "yScale": 0, "yOffset": 0 },
      "automaticSize": "Y", "layoutOrder": 0, "zIndex": 1,
      "background": { "color": [255, 255, 255], "transparency": 1 },
      "text": {
        "content": "Hello", "fontFamily": "Gotham", "fontWeight": 700, "italic": false,
        "size": 24, "color": [205, 214, 244], "transparency": 0,
        "alignX": "Center", "alignY": "Center", "lineHeight": 1, "wrapped": true
      }
    }
  ]
}
```

Expected Luau (inside a ScreenGui called `screenGui`):

```lua
local card = new("Frame", {
	Name = "Card",
	AnchorPoint = Vector2.new(0.5, 0.5),
	Position = UDim2.new(0.5, 0, 0.5, 0),
	Size = UDim2.new(0, 320, 0, 160),
	ZIndex = 1,
	BackgroundColor3 = Color3.fromRGB(30, 30, 46),
	BackgroundTransparency = 0,
	BorderSizePixel = 0,
}, screenGui)
new("UICorner", { CornerRadius = UDim.new(0, 16) }, card)
new("UIListLayout", {
	FillDirection = Enum.FillDirection.Vertical,
	Padding = UDim.new(0, 8),
	HorizontalAlignment = Enum.HorizontalAlignment.Center,
	VerticalAlignment = Enum.VerticalAlignment.Center,
	SortOrder = Enum.SortOrder.LayoutOrder,
}, card)
new("UIPadding", {
	PaddingLeft = UDim.new(0, 16),
	PaddingTop = UDim.new(0, 16),
	PaddingRight = UDim.new(0, 16),
	PaddingBottom = UDim.new(0, 16),
}, card)

new("TextLabel", {
	Name = "Title",
	AnchorPoint = Vector2.new(0, 0),
	Size = UDim2.new(1, 0, 0, 0),
	AutomaticSize = Enum.AutomaticSize.Y,
	LayoutOrder = 0,
	ZIndex = 1,
	BackgroundColor3 = Color3.fromRGB(255, 255, 255),
	BackgroundTransparency = 1,
	BorderSizePixel = 0,
	Text = "Hello",
	FontFace = Font.fromEnum(Enum.Font.GothamBold),
	TextSize = 24,
	TextColor3 = Color3.fromRGB(205, 214, 244),
	TextTransparency = 0,
	TextXAlignment = Enum.TextXAlignment.Center,
	TextYAlignment = Enum.TextYAlignment.Center,
	TextWrapped = true,
	LineHeight = 1,
}, card)
```

The helper:

```lua
local function new(className, props, parent)
	local instance = Instance.new(className)
	for key, value in pairs(props) do
		instance[key] = value
	end
	instance.Parent = parent
	return instance
end
```
