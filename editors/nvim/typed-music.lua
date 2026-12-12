-- TypedMusic in Neovim (0.11 or later).
--
-- Put this file in your config (e.g. `lua/config/typed-music.lua`) and `require` it.
-- It uses the build in ~/Documents/development/TypedMusic (debug first, then release),
-- or else `typed-music` on the PATH.
--
--   :TypedMusicRun          run `main` of the current file (also the "▶ Run" lens)
--   :TypedMusicPlay [NAME]  play a chords/phrase constant (default: the word under the cursor)
--   :TypedMusicStop         stop playing
--
-- Formatting happens on save. Hover (K), go to definition, rename, code actions (the
-- candidates for `?`), completion, inlay hints and semantic highlighting come from the
-- usual LSP mappings.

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

local capabilities = vim.lsp.protocol.make_client_capabilities()
local ok, cmp = pcall(require, 'cmp_nvim_lsp')
if ok then
  capabilities = vim.tbl_deep_extend('force', capabilities, cmp.default_capabilities())
end

vim.lsp.config('typed_music', {
  cmd = { binary(), 'lsp' },
  filetypes = { 'typedmusic' },
  -- every file is the root of its own imports, as on the command line
  root_dir = function(bufnr, on_dir)
    on_dir(vim.fs.dirname(vim.api.nvim_buf_get_name(bufnr)))
  end,
  capabilities = capabilities,
  init_options = {
    language = 'ja',
    inlayHints = { types = true, chordDegrees = true },
    previewTempo = 120,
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
  exec('typed-music.stop', {})
end, { desc = 'Stop playing' })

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
