-- TypedMusic in Neovim (0.11 or later).
--
-- Put this file in your config (e.g. `lua/config/typed-music.lua`) and `require` it.
-- It uses the build in ~/Documents/development/TypedMusic (debug first, then release),
-- or else `typed-music` on the PATH.
--
--   :TypedMusicRun          run `main` of the current file (also the "▶ Run" lens)
--   :TypedMusicPlay [NAME]  play a chords/phrase constant (default: the word under the cursor)
--   :TypedMusicStop         stop playing
--   :TypedMusicFetch        fetch the packages typed-music.toml asks for (also a code
--                           action on an import of a package that is not fetched)
--
-- Formatting happens on save. Hover (K), go to definition, rename, code actions (the
-- candidates for `?`), completion, inlay hints and semantic highlighting come from the
-- usual LSP mappings.
--
-- While a song plays, the notes sounding light up, each track in its own colour
-- (TypedMusicTrack1 to TypedMusicTrack4, then round again), and so do the chord
-- symbols the accompaniment is playing (TypedMusicChord). Set these highlight groups
-- to change the colours.

vim.filetype.add { extension = { tm = 'typedmusic' } }

local function binary()
  -- a development build first, as for tyml: the debug one, then release, then the PATH
  for _, candidate in ipairs {
    vim.fn.expand '~/Documents/development/TypedMusic/target/debug/typed-music',
    vim.fn.expand '~/Documents/development/TypedMusic/target/release/typed-music',
    vim.fn.exepath 'typed-music',
  } do
    if candidate ~= '' and vim.fn.executable(candidate) == 1 then
      return candidate
    end
  end
  return 'typed-music'
end

-- ---- playback highlighting ---------------------------------------------------------
-- The server sends the whole timeline when a score starts (typedMusic/playbackStarted),
-- its position a few times a second, and typedMusic/playbackStopped. Each written place
-- is anchored with an extmark, so it follows edits; a timer lights up what sounds now.

local playback = {
  anchors = vim.api.nvim_create_namespace 'typed_music_playback_anchors',
  lights = vim.api.nvim_create_namespace 'typed_music_playback',
  started = nil,
  -- span index -> { buf, id }
  marks = {},
  position = 0,
  at = 0,
  timer = nil,
  shown = nil,
}

for name, colours in pairs {
  TypedMusicTrack1 = { bg = '#5c4b12', bold = true },
  TypedMusicTrack2 = { bg = '#0f4760', bold = true },
  TypedMusicTrack3 = { bg = '#28552b', bold = true },
  TypedMusicTrack4 = { bg = '#66223f', bold = true },
  TypedMusicChord = { bg = '#4a2a66', bold = true, underline = true },
} do
  colours.default = true
  vim.api.nvim_set_hl(0, name, colours)
end

local function now_ms()
  return vim.uv.hrtime() / 1e6
end

local function loaded_buffer(uri)
  for _, buf in ipairs(vim.api.nvim_list_bufs()) do
    if vim.api.nvim_buf_is_loaded(buf) and vim.uri_from_bufnr(buf) == uri then
      return buf
    end
  end
end

--- A byte column from an LSP (UTF-16) one.
local function byte_column(buf, row, character)
  local line = vim.api.nvim_buf_get_lines(buf, row, row + 1, false)[1] or ''
  local ok, column = pcall(vim.str_byteindex, line, 'utf-16', character, false)
  return ok and column or math.min(character, #line)
end

--- Anchors the spans of the timeline that are in `buf`.
local function anchor(buf)
  local started = playback.started
  if not started then
    return
  end
  local uri = vim.uri_from_bufnr(buf)
  local lines = vim.api.nvim_buf_line_count(buf)
  for index, span in ipairs(started.spans) do
    if not playback.marks[index] and started.files[span.file + 1].uri == uri then
      local range = span.range
      if range['end'].line < lines then
        local id = vim.api.nvim_buf_set_extmark(
          buf,
          playback.anchors,
          range.start.line,
          byte_column(buf, range.start.line, range.start.character),
          {
            end_row = range['end'].line,
            end_col = byte_column(buf, range['end'].line, range['end'].character),
            right_gravity = false,
            end_right_gravity = true,
            invalidate = true,
          }
        )
        playback.marks[index] = { buf = buf, id = id }
      end
    end
  end
end

local function clear()
  for _, buf in ipairs(vim.api.nvim_list_bufs()) do
    if vim.api.nvim_buf_is_valid(buf) then
      vim.api.nvim_buf_clear_namespace(buf, playback.lights, 0, -1)
    end
  end
end

local function frame()
  local started = playback.started
  if not started then
    return
  end
  local moved = math.max(0, (now_ms() - playback.at) / 1000)
  local time = math.min(playback.position + math.min(moved, 0.5), started.duration)
  local lit, keys = {}, {}
  for _, event in ipairs(started.events) do
    if event.start > time then
      break
    end
    if time < event['end'] and playback.marks[event.span + 1] then
      local kind = started.spans[event.span + 1].kind
      local group = kind == 'chord' and 'TypedMusicChord' or ('TypedMusicTrack' .. (event.track % 4 + 1))
      local key = event.span .. group
      if not keys[key] then
        keys[key] = true
        table.insert(lit, { mark = playback.marks[event.span + 1], group = group, key = key })
      end
    end
  end
  local shown = {}
  for _, light in ipairs(lit) do
    table.insert(shown, light.key)
  end
  shown = table.concat(shown, ',')
  if shown == playback.shown then
    return
  end
  playback.shown = shown
  clear()
  for _, light in ipairs(lit) do
    local buf = light.mark.buf
    if vim.api.nvim_buf_is_valid(buf) then
      local mark = vim.api.nvim_buf_get_extmark_by_id(buf, playback.anchors, light.mark.id, { details = true })
      local details = mark[3]
      if mark[1] and details and not details.invalid then
        vim.api.nvim_buf_set_extmark(buf, playback.lights, mark[1], mark[2], {
          end_row = details.end_row,
          end_col = details.end_col,
          hl_group = light.group,
          priority = 200,
        })
      end
    end
  end
end

local function stop_highlighting()
  if playback.timer then
    playback.timer:stop()
    playback.timer:close()
    playback.timer = nil
  end
  playback.started = nil
  playback.marks = {}
  playback.shown = nil
  clear()
  for _, buf in ipairs(vim.api.nvim_list_bufs()) do
    if vim.api.nvim_buf_is_valid(buf) then
      vim.api.nvim_buf_clear_namespace(buf, playback.anchors, 0, -1)
    end
  end
end

local handlers = {
  ['typedMusic/playbackStarted'] = function(_, started)
    stop_highlighting()
    playback.started = started
    playback.position, playback.at = 0, now_ms()
    for _, file in ipairs(started.files) do
      local buf = loaded_buffer(file.uri)
      if buf then
        anchor(buf)
      end
    end
    playback.timer = vim.uv.new_timer()
    playback.timer:start(0, 33, vim.schedule_wrap(frame))
  end,
  ['typedMusic/playbackPosition'] = function(_, params)
    if playback.started and playback.started.id == params.id then
      playback.position, playback.at = params.seconds, now_ms()
    end
  end,
  ['typedMusic/playbackStopped'] = function(_, params)
    if playback.started and playback.started.id == params.id then
      stop_highlighting()
    end
  end,
}

vim.api.nvim_create_autocmd('BufReadPost', {
  group = vim.api.nvim_create_augroup('user-typed-music-playback', { clear = true }),
  pattern = '*.tm',
  callback = function(ev)
    anchor(ev.buf)
  end,
})

local capabilities = vim.lsp.protocol.make_client_capabilities()
local ok, cmp = pcall(require, 'cmp_nvim_lsp')
if ok then
  capabilities = vim.tbl_deep_extend('force', capabilities, cmp.default_capabilities())
end

vim.lsp.config('typed_music', {
  cmd = { binary(), 'lsp' },
  filetypes = { 'typedmusic' },
  -- the project's root, as on the command line: the directory of typed-music.toml,
  -- else the file's own
  root_dir = function(bufnr, on_dir)
    local name = vim.api.nvim_buf_get_name(bufnr)
    local env = vim.env.TYPED_MUSIC_CACHE
    local cache = (env and env ~= '') and env
      or vim.fs.joinpath(
        (vim.env.XDG_CACHE_HOME and vim.env.XDG_CACHE_HOME ~= '') and vim.env.XDG_CACHE_HOME
          or vim.fs.joinpath(vim.env.HOME or '', '.cache'),
        'typed-music'
      )
    if vim.startswith(name, cache .. '/') then
      -- std or a package, opened from "go to definition": the server that led there
      local c = vim.lsp.get_clients({ name = 'typed_music' })[1]
      if c and c.root_dir then
        return on_dir(c.root_dir)
      end
    end
    on_dir(vim.fs.root(bufnr, 'typed-music.toml') or vim.fs.dirname(name))
  end,
  capabilities = capabilities,
  handlers = handlers,
  init_options = {
    language = 'ja',
    inlayHints = { types = true, chordDegrees = true },
    previewTempo = 120,
    playbackEvents = true,
  },
})
vim.lsp.enable 'typed_music'

local function client(bufnr)
  return vim.lsp.get_clients({ bufnr = bufnr, name = 'typed_music' })[1]
end

local function exec(command, arguments)
  local bufnr = vim.api.nvim_get_current_buf()
  local c = client(bufnr)
  if not c then
    vim.notify('[typed-music] the language server is not running', vim.log.levels.WARN)
    return
  end
  c:exec_cmd({ title = command, command = command, arguments = arguments }, { bufnr = bufnr })
end

vim.api.nvim_create_user_command('TypedMusicRun', function()
  exec('typed-music.run', { vim.uri_from_bufnr(0) })
end, { desc = 'Run main of this TypedMusic file' })

vim.api.nvim_create_user_command('TypedMusicPlay', function(opts)
  local name = opts.args ~= '' and opts.args or vim.fn.expand '<cword>'
  exec('typed-music.play', { vim.uri_from_bufnr(0), name })
end, { nargs = '?', desc = 'Play a chords/phrase constant' })

vim.api.nvim_create_user_command('TypedMusicStop', function()
  stop_highlighting()
  exec('typed-music.stop', {})
end, { desc = 'Stop playing' })

vim.api.nvim_create_user_command('TypedMusicFetch', function()
  exec('typed-music.fetch', { vim.uri_from_bufnr(0) })
end, { desc = 'Fetch the packages of this TypedMusic project' })

vim.api.nvim_create_autocmd('FileType', {
  group = vim.api.nvim_create_augroup('user-typed-music', { clear = true }),
  pattern = 'typedmusic',
  callback = function(ev)
    vim.bo[ev.buf].commentstring = '// %s'
    vim.bo[ev.buf].expandtab = true
    vim.bo[ev.buf].shiftwidth = 4
    vim.bo[ev.buf].tabstop = 4

    local map = function(lhs, rhs, desc)
      vim.keymap.set('n', lhs, rhs, { buffer = ev.buf, desc = desc })
    end
    map('<leader>mr', '<cmd>TypedMusicRun<cr>', 'TypedMusic: run')
    map('<leader>mp', '<cmd>TypedMusicPlay<cr>', 'TypedMusic: play the constant under the cursor')
    map('<leader>ms', '<cmd>TypedMusicStop<cr>', 'TypedMusic: stop')
    map('<leader>ml', vim.lsp.codelens.run, 'TypedMusic: run the lens on this line')

    -- the ▶ Run / ▶ Play lenses
    if vim.lsp.codelens.enable then
      pcall(vim.lsp.codelens.enable, true, { bufnr = ev.buf })
    else
      vim.api.nvim_create_autocmd({ 'BufEnter', 'InsertLeave', 'TextChanged' }, {
        buffer = ev.buf,
        callback = function()
          vim.lsp.codelens.refresh { bufnr = ev.buf }
        end,
      })
    end

    vim.api.nvim_create_autocmd('BufWritePre', {
      buffer = ev.buf,
      callback = function()
        -- an autosave while typing must not move the text under the cursor
        local mode = vim.api.nvim_get_mode().mode
        if mode:sub(1, 1) == 'i' or mode:sub(1, 1) == 'R' then
          return
        end
        if client(ev.buf) then
          vim.lsp.buf.format { bufnr = ev.buf, name = 'typed_music', timeout_ms = 2000 }
        end
      end,
    })
  end,
})
