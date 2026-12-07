-- Pover's bridge to Path of Building: answers the requests of the PoB worker, one JSON object per call.
--
-- Two enemy contexts: "map" (enemy is not a boss, at the character's level: the hit damage that matters while
-- mapping) and "boss" (the boss kind the player picked: the DPS that matters against bosses). The build's other
-- config inputs are kept as the player set them in PoB. Nothing is ever saved: a build loaded from XML has no file.

local json = require("dkjson")

local OFFENCE = {
	"AverageHit", "AverageDamage", "TotalDPS", "CombinedDPS", "FullDPS", "TotalDot", "Speed", "HitChance",
	"CritChance", "CritMultiplier",
}
local DEFENCE = {
	"Life", "EnergyShield", "Mana", "Spirit", "TotalEHP", "Armour", "Evasion", "EvadeChance", "EffectiveBlockChance",
	"DeflectChance", "FireResist", "ColdResist", "LightningResist", "ChaosResist", "EffectiveMovementSpeedMod", "Str",
	"Dex", "Int",
}
local BOSS_KINDS = { Boss = true, Pinnacle = true, Uber = true }

local state = { boss = "Pinnacle", context = nil, loaded = false }

local function obj(t)
	return setmetatable(t or { }, { __jsontype = "object" })
end
local function arr(t)
	return setmetatable(t or { }, { __jsontype = "array" })
end
local function num(v)
	if type(v) ~= "number" or v ~= v or v == math.huge or v == -math.huge then
		return nil
	end
	return v
end
local function clean(text)
	return text and StripEscapes(tostring(text)) or nil
end

-- The build tab draws its current view every frame; the notes view is the cheapest.
local buildInit = build.Init
build.Init = function(self, ...)
	buildInit(self, ...)
	self.viewMode = "NOTES"
end

local function recalc()
	build.buildFlag = true
	runCallback("OnFrame")
end

local function settle()
	for _ = 1, 4 do
		local level = build.characterLevel
		runCallback("OnFrame")
		if not build.buildFlag and build.characterLevel == level then
			break
		end
	end
end

local function env()
	return build.calcsTab.mainEnv
end

-- The actor whose damage the main skill deals: the minion for minion skills.
local function offenceOutput(output)
	local player = env() and env().player
	if player and player.mainSkill and player.mainSkill.minion and output.Minion then
		return output.Minion
	end
	return output
end

local function pick(output)
	local out = obj()
	local off = offenceOutput(output)
	for _, key in ipairs(OFFENCE) do
		out[key] = num(off[key])
	end
	for _, key in ipairs(DEFENCE) do
		out[key] = num(output[key])
	end
	-- What Pover shows: the average hit (attacks: the main hand's, before accuracy) and the skill's whole DPS.
	out.Hit = num(off.AverageHit) or num(off.MainHand and off.MainHand.AverageHit)
		or num(off.OffHand and off.OffHand.AverageHit) or num(off.AverageDamage)
	out.Dps = num(off.CombinedDPS) or num(off.TotalDPS)
	return out
end

local function setContext(context)
	if state.context == context then
		return
	end
	local value = context == "map" and "None" or state.boss
	local config = build.configTab
	config.input.enemyIsBoss = value
	local control = config.varControls and config.varControls.enemyIsBoss
	if control then
		control:SelByValue(value, "val")
	end
	config:BuildModList()
	recalc()
	state.context = context
end

-- Both contexts, the current one first (each switch is a full recalculation).
local function contexts()
	if state.context == "map" then
		return { "map", "boss" }
	end
	return { "boss", "map" }
end

local function mainSkillName()
	local player = env() and env().player
	local skill = player and player.mainSkill
	if not skill then
		return nil
	end
	local ok, name = pcall(build.calcsTab.calcs.getActiveSkillDisplayName, skill)
	if ok and name then
		return clean(name)
	end
	return skill.activeEffect and skill.activeEffect.grantedEffect and skill.activeEffect.grantedEffect.name
end

local function groups()
	local list = arr()
	for index, group in ipairs(build.skillsTab.socketGroupList) do
		local skills = arr()
		for _, activeSkill in ipairs(group.displaySkillList or { }) do
			local ok, name = pcall(build.calcsTab.calcs.getActiveSkillDisplayName, activeSkill)
			skills[#skills + 1] = clean(ok and name or "?")
		end
		if #skills > 0 then
			list[#list + 1] = obj({
				index = index,
				label = clean(group.displayLabel or group.label) or ("#" .. index),
				enabled = group.enabled ~= false,
				skills = skills,
				active = group.mainActiveSkill or 1,
			})
		end
	end
	return list
end

local function sets(order, all, active)
	local list = arr()
	for _, id in ipairs(order or { }) do
		local set = all[id]
		if set then
			list[#list + 1] = obj({ id = id, title = clean(set.title) or "Default", active = id == active })
		end
	end
	return list
end

local function specs()
	local list = arr()
	for id, spec in ipairs(build.treeTab.specList) do
		list[#list + 1] = obj({ id = id, title = clean(spec.title) or "Default", active = id == build.treeTab.activeSpec })
	end
	return list
end

local function loadouts()
	local list = arr()
	pcall(function()
		build:SyncLoadouts()
	end)
	local control = build.controls and build.controls.buildLoadouts
	for _, value in ipairs(control and control.list or { }) do
		if type(value) == "string" and not value:match("^%^7%^7") and value ~= "No Loadouts" then
			list[#list + 1] = clean(value)
		end
	end
	return list
end

local function summary()
	local stats = obj()
	for _, context in ipairs(contexts()) do
		setContext(context)
		stats[context] = pick(build.calcsTab.mainOutput)
	end
	local spec = build.spec
	return obj({
		class = spec and spec.curClassName,
		ascendancy = spec and spec.curAscendClassName ~= "None" and spec.curAscendClassName or nil,
		level = build.characterLevel,
		main_skill = mainSkillName(),
		main_group = build.mainSocketGroup,
		groups = groups(),
		item_sets = sets(build.itemsTab.itemSetOrderList, build.itemsTab.itemSets, build.itemsTab.activeItemSetId),
		specs = specs(),
		skill_sets = sets(build.skillsTab.skillSetOrderList, build.skillsTab.skillSets, build.skillsTab.activeSkillSetId),
		loadouts = loadouts(),
		boss_kind = state.boss,
		map = stats.map,
		boss = stats.boss,
	})
end

-- PoB's own comparison (buildMode:CompareStatList): every display stat that changes.
local function changes(baseOutput, newOutput)
	local list = arr()
	local player = env().player
	local flags = player.mainSkill and player.mainSkill.activeEffect.statSet.skillFlags or { }
	for _, statData in ipairs(build.displayStats) do
		if statData.stat and (not statData.flag or flags[statData.flag]) and not statData.childStat
			and statData.stat ~= "SkillDPS" then
			local after = newOutput[statData.stat] or 0
			local before = baseOutput[statData.stat] or 0
			local diff = after - before
			if statData.stat == "FullDPS" and not newOutput[statData.stat] then
				diff = 0
			end
			if type(diff) == "number" and (diff > 0.001 or diff < -0.001)
				and (not statData.condFunc or statData.condFunc(after, newOutput) or statData.condFunc(before, baseOutput)) then
				local scale = (statData.pc or statData.mod) and 100 or 1
				local percent
				if statData.compPercent and after ~= 0 and before ~= 0 then
					percent = num(after / before * 100 - 100)
				end
				list[#list + 1] = obj({
					label = clean(statData.label),
					diff = clean(formatNumSep(string.format("%+" .. statData.fmt, diff * scale))),
					percent = percent,
					better = (statData.lowerIsBetter and diff < 0) or (not statData.lowerIsBetter and diff > 0),
				})
			end
		end
	end
	return list
end

local commands = { }

function commands.ping()
	return obj({ version = POVER_POB_VERSION })
end

function commands.load(p)
	if type(p.xml) ~= "string" or p.xml == "" then
		error("no build XML")
	end
	loadBuildFromXML(p.xml, p.name or "")
	settle()
	if not build.calcsTab or not build.calcsTab.mainOutput then
		error("Path of Building could not read this build")
	end
	state.loaded = true
	state.context = nil
	-- The boss the player picked in Pover, else the one the build is set up against in PoB.
	local buildBoss = build.configTab.input.enemyIsBoss
	if BOSS_KINDS[p.boss] then
		state.boss = p.boss
	elseif BOSS_KINDS[buildBoss] then
		state.boss = buildBoss
	end
	return summary()
end

local function needBuild()
	if not state.loaded then
		error("no build loaded")
	end
end

function commands.summary()
	needBuild()
	return summary()
end

-- Picks what to calculate: { group, skill, item_set, spec, skill_set, loadout, boss }, any of them.
function commands.set(p)
	needBuild()
	if p.loadout then
		local loadout = build:GetLoadoutByName(p.loadout)
		if not loadout then
			error("no loadout " .. tostring(p.loadout))
		end
		build:SetActiveLoadout(loadout)
	end
	if p.spec and build.treeTab.specList[p.spec] then
		build.treeTab:SetActiveSpec(p.spec)
	end
	if p.item_set and build.itemsTab.itemSets[p.item_set] then
		build.itemsTab:SetActiveItemSet(p.item_set)
	end
	if p.skill_set and build.skillsTab.skillSets[p.skill_set] then
		build.skillsTab:SetActiveSkillSet(p.skill_set)
	end
	settle()
	if p.group then
		local group = build.skillsTab.socketGroupList[p.group]
		if not group then
			error("no skill group " .. tostring(p.group))
		end
		build.mainSocketGroup = p.group
		if p.skill and group.displaySkillList and group.displaySkillList[p.skill] then
			group.mainActiveSkill = p.skill
		end
		build.modFlag = true
	end
	if BOSS_KINDS[p.boss] then
		state.boss = p.boss
	end
	-- Recalculate in both contexts from here.
	state.context = nil
	recalc()
	return summary()
end

local function parseItem(text)
	if type(text) ~= "string" or text == "" then
		error("no item text")
	end
	local item = new("Item", (text:gsub("\r\n", "\n")))
	if not item.base then
		error("Path of Building could not read this item")
	end
	return item
end

-- The item in every slot it fits, as PoB's item tooltip does it.
function commands.compare(p)
	needBuild()
	local item = parseItem(p.item)
	local items = build.itemsTab
	items:UpdateSockets()
	local slots = { }
	for _, slot in ipairs(items.orderedSlots) do
		local fits = items:IsItemValidForSlot(item, slot.slotName) and not slot.inactive
			and (not slot.weaponSet or slot.weaponSet == (items.activeItemSet.useSecondWeaponSet and 2 or 1))
			and (slot.shown == nil or slot.shown == true or (type(slot.shown) == "function" and slot.shown()))
		if fits then
			slots[#slots + 1] = slot
		end
	end
	local result = arr()
	for i, slot in ipairs(slots) do
		local current = items.items[slot.selItemId]
		result[i] = obj({
			slot = slot.slotName,
			label = clean(slot.label or slot.slotName),
			current = current and clean(current.name) or nil,
		})
	end
	for _, context in ipairs(contexts()) do
		setContext(context)
		local calcFunc, calcBase = build.calcsTab:GetMiscCalculator()
		for i, slot in ipairs(slots) do
			local output = calcFunc({ repSlotName = slot.slotName, repItem = item }, true)
			result[i][context] = obj({ before = pick(calcBase), after = pick(output) })
			result[i][context .. "_changes"] = changes(calcBase, output)
		end
	end
	return obj({
		name = clean(item.title or item.name),
		base = item.baseName,
		rarity = item.rarity,
		type = item.base.type,
		slots = result,
	})
end

function pover_handle(line)
	local id
	local ok, reply = xpcall(function()
		local request = json.decode(line)
		if type(request) ~= "table" then
			error("bad request")
		end
		id = request.id
		local command = commands[request.cmd]
		if not command then
			error("unknown command " .. tostring(request.cmd))
		end
		return command(request)
	end, debug.traceback)
	if ok then
		return json.encode({ id = id, ok = true, result = reply })
	end
	io.stderr:write(tostring(reply), "\n")
	local message = tostring(reply):match("^[^\n]*") or "error"
	message = message:gsub("^[^:]*%.lua:%d+: ", "")
	return json.encode({ id = id, ok = false, error = message })
end
