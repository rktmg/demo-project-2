-- Managed by DroidDesk: dialogs, menus and splash screens keep their own size.
if get_window_type() == "WINDOW_TYPE_NORMAL" then
  -- Fit the window to the screen first so "restore" returns to a size
  -- that is still usable on a phone, then open it maximized.
  if get_screen_geometry then
    local screen_w, screen_h = get_screen_geometry()
    local w = math.floor(screen_w * 0.9)
    local h = math.floor(screen_h * 0.8)
    local x = math.floor((screen_w - w) / 2)
    -- A window can insist on more width than the screen has. Window managers do not
    -- maximize it then; from the left edge at least its menus can be reached.
    local _, _, wanted = get_window_geometry()
    if wanted and wanted > screen_w then x = 0 end
    set_window_geometry(x, math.floor((screen_h - h) / 2), w, h)
  end
  maximize()
end
