-- Runs Path of Building (PoE2) without its window, inside Pover's PoB worker process.
-- Adapted from Path of Building's src/HeadlessWrapper.lua (Path of Building Community, MIT, Copyright (c) 2016
-- David Gowor; see NOTICE.md).
--
-- The worker's working folder is the PoB install, so every path here is relative to it. Pover's host provides
-- Inflate, Deflate and GetTime (native); POVER_USER_PATH is the player's Documents folder, where PoB keeps its
-- settings. Nothing here writes to the PoB folder or to the player's builds.

-- Console output must not reach stdout: the worker answers Pover there.
function print(...)
	local parts = { }
	for i = 1, select("#", ...) do
		parts[#parts + 1] = tostring(select(i, ...))
	end
	io.stderr:write(table.concat(parts, "\t"), "\n")
end
io.stdout = io.stderr
arg = { }

package.path = "./?.lua;./lua/?.lua;./lua/?/init.lua;" .. package.path
package.cpath = "./?.dll;" .. package.cpath

-- Callbacks
local callbackTable = { }
local mainObject
function runCallback(name, ...)
	if callbackTable[name] then
		return callbackTable[name](...)
	elseif mainObject and mainObject[name] then
		return mainObject[name](mainObject, ...)
	end
end
function SetCallback(name, func)
	callbackTable[name] = func
end
function GetCallback(name)
	return callbackTable[name]
end
function SetMainObject(obj)
	mainObject = obj
end

-- Image handles
local imageHandleClass = { }
imageHandleClass.__index = imageHandleClass
function NewImageHandle()
	return setmetatable({ }, imageHandleClass)
end
function imageHandleClass:Load(fileName, ...)
	self.valid = true
end
function imageHandleClass:Unload()
	self.valid = false
end
function imageHandleClass:IsValid()
	return self.valid
end
function imageHandleClass:SetLoadingPriority(pri) end
function imageHandleClass:ImageSize()
	return 1, 1
end

-- Rendering
function RenderInit(flag, ...) end
function GetScreenSize()
	return 1920, 1080
end
function GetScreenScale()
	return 1
end
function GetVirtualScreenSize()
	return GetScreenSize()
end
function GetDPIScaleOverridePercent()
	return 1
end
function SetDPIScaleOverridePercent(scale) end
function SetClearColor(r, g, b, a) end
function SetDrawLayer(layer, subLayer) end
function SetViewport(x, y, width, height) end
function SetDrawColor(r, g, b, a) end
function GetDrawColor(r, g, b, a) end
function DrawImage(imgHandle, left, top, width, height, tcLeft, tcTop, tcRight, tcBottom) end
function DrawImageQuad(imageHandle, x1, y1, x2, y2, x3, y3, x4, y4, s1, t1, s2, t2, s3, t3, s4, t4) end
function DrawString(left, top, align, height, font, text) end
function DrawStringWidth(height, font, text)
	return 1
end
function DrawStringCursorIndex(height, font, text, cursorX, cursorY)
	return 0
end
function StripEscapes(text)
	return text:gsub("%^%d", ""):gsub("%^x%x%x%x%x%x%x", "")
end
function GetAsyncCount()
	return 0
end

-- Search handles
function NewFileSearch() end

-- General functions
function SetWindowTitle(title) end
function GetCursorPos()
	return 0, 0
end
function SetCursorPos(x, y) end
function ShowCursor(doShow) end
function IsKeyDown(keyName) end
function Copy(text) end
function Paste() end
function GetScriptPath()
	return "."
end
function GetRuntimePath()
	return "."
end
function GetUserPath()
	return POVER_USER_PATH
end
function MakeDir(path) end
function RemoveDir(path) end
function SetWorkDir(path) end
function GetWorkDir()
	return "."
end
function LaunchSubScript(scriptText, funcList, subList, ...) end
function AbortSubScript(ssID) end
function IsSubScriptRunning(ssID) end
function LoadModule(fileName, ...)
	if not fileName:match("%.lua") then
		fileName = fileName .. ".lua"
	end
	local func, err = loadfile(fileName)
	if func then
		return func(...)
	else
		error("LoadModule() error loading '" .. fileName .. "': " .. err)
	end
end
function PLoadModule(fileName, ...)
	if not fileName:match("%.lua") then
		fileName = fileName .. ".lua"
	end
	local func, err = loadfile(fileName)
	if not func then
		error("PLoadModule() error loading '" .. fileName .. "': " .. err)
	end
	local errMsg, module = PCall(func, ...)
	if not errMsg and fileName == "Modules/Main.lua" and type(module) == "table" then
		-- Read the player's PoB settings, but don't reopen the last build they had open.
		local loadSettings = module.LoadSettings
		module.LoadSettings = function(self)
			return loadSettings(self, true)
		end
	end
	return errMsg, module
end
function PCall(func, ...)
	local ret = { pcall(func, ...) }
	if ret[1] then
		table.remove(ret, 1)
		return nil, unpack(ret)
	else
		return ret[2]
	end
end
function ConPrintf(fmt, ...)
	io.stderr:write(string.format(fmt, ...), "\n")
end
function ConPrintTable(tbl, noRecurse) end
function ConExecute(cmd) end
function ConClear() end
function SpawnProcess(cmdName, args) end
function OpenURL(url) end
function SetProfiling(isEnabled) end
function Restart() end
function Exit() end
function TakeScreenshot() end
function GetCloudProvider(fullPath)
	return nil, nil, nil
end

-- Never write outside PoB's own caches, never delete or rename anything, never run a first-install update.
do
	local l_open = io.open
	local cache = { "^TreeData/", "^Data/TimelessJewelData/" }
	io.open = function(name, mode)
		local path = tostring(name):gsub("\\", "/"):gsub("^%./", "")
		if path == "first.run" then
			return nil, "first.run is ignored"
		end
		if mode and mode:find("[wa+]") then
			local ok = false
			for _, prefix in ipairs(cache) do
				if path:match(prefix) then
					ok = true
				end
			end
			if not ok then
				return nil, "Pover's PoB worker does not write " .. path
			end
		end
		return l_open(name, mode)
	end
	os.remove = function(name)
		return nil, "Pover's PoB worker does not delete files"
	end
	os.rename = function(name)
		return nil, "Pover's PoB worker does not rename files"
	end
end

-- No network: PoB's updater and downloads are left out.
local l_require = require
function require(name)
	if name == "lcurl.safe" then
		return
	end
	return l_require(name)
end

dofile("Launch.lua")

-- Never update or change the player's PoB.
mainObject.CheckForUpdate = function() end

runCallback("OnInit")
runCallback("OnFrame") -- One frame for everything to initialise

if mainObject.promptMsg then
	error("Path of Building could not start: " .. tostring(mainObject.promptMsg))
end

build = mainObject.main.modes["BUILD"]

function loadBuildFromXML(xmlText, name)
	mainObject.main:SetMode("BUILD", false, name or "", xmlText)
	runCallback("OnFrame")
end

POVER_POB_VERSION = mainObject.versionNumber
