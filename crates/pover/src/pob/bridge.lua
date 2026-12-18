-- Pover's bridge to Path of Building: answers the requests of the PoB worker, one JSON object per call.
--
-- Two enemy contexts: "map" (enemy is not a boss, at the character's level: the hit damage that matters while
-- mapping) and "boss" (the boss kind the player picked: the DPS that matters against bosses). The build's other
-- config inputs are kept as the player set them in PoB. Nothing is ever saved: a build loaded from XML has no file.
-- Gem, passive and item changes tried in Pover are applied to the build's own (kept aside). They leave the worker only
-- as a build code, or as the build's own items, tree and skill set that Pover writes over them in the build's file.

local json = require("dkjson")

local OFFENCE = {
	"AverageHit", "AverageDamage", "TotalDPS", "CombinedDPS", "FullDPS", "TotalDot", "Speed", "HitChance",
	"CritChance", "PreEffectiveCritChance", "CritMultiplier",
}
local DEFENCE = {
	"Life", "EnergyShield", "Mana", "Spirit", "TotalEHP", "Armour", "Evasion", "EvadeChance", "EffectiveBlockChance",
	"DeflectChance", "FireResist", "ColdResist", "LightningResist", "ChaosResist", "EffectiveMovementSpeedMod", "Str",
	"Dex", "Int",
}
local BOSS_KINDS = { Boss = true, Pinnacle = true, Uber = true }

-- `gems`: the build's own gems, kept the first time Pover changes one; `edited`: Pover's gem changes are in.
-- `tree`, `treeEdited`: the same for the passive tree; `items`, `itemsEdited`: for the items worn.
-- `weaponSets`: each item set's weapon set as the build's file has it (Pover's pick isn't saved).
-- `base`: PoB's numbers per context, until the next calculation.
-- `own`: the build's own numbers per context while Pover's changes are in, until another pick or build.
local state = {
	boss = "Pinnacle", context = nil, loaded = false, gems = nil, edited = false, tree = nil, treeEdited = false,
	items = nil, itemsEdited = false, weaponSets = nil, viewMode = nil, base = nil, own = nil,
}

-- PoB's accelerated calculation for trying one gem after another (as its gem list sorted by DPS does it).
local FAST = { nodeAlloc = true, requirementsItems = true, requirementsGems = true, skipEHP = true }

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
-- How much bigger `after` is than `before`, in percent.
local function pct(before, after)
	if not before or not after or before <= 0 then
		return nil
	end
	return num((after / before - 1) * 100)
end

-- The build tab draws its current view every frame; the notes view is the cheapest.
local buildInit = build.Init
build.Init = function(self, ...)
	buildInit(self, ...)
	self.viewMode = "NOTES"
end

local function recalc()
	state.base = nil
	build.buildFlag = true
	runCallback("OnFrame")
end

local function settle()
	state.base = nil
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

local perUse

local function pick(output)
	local out = obj()
	local off = offenceOutput(output)
	for _, key in ipairs(OFFENCE) do
		out[key] = num(off[key])
	end
	for _, key in ipairs(DEFENCE) do
		out[key] = num(output[key])
	end
	-- Each resistance's cap (75% unless the build raises it), so a resistance under it can say by how much.
	local player = env() and env().player
	local modDB = player and player.modDB
	if modDB then
		for _, elem in ipairs({ "Fire", "Cold", "Lightning", "Chaos" }) do
			local ok, max = pcall(function()
				local over = modDB:Override(nil, elem .. "ResistMax")
				if over then
					return over
				end
				local sum = elem == "Chaos" and modDB:Sum("BASE", nil, "ChaosResistMax")
					or modDB:Sum("BASE", nil, elem .. "ResistMax", "ElementalResistMax")
				return math.min(data.misc.MaxResistCap, sum)
			end)
			if ok then
				out[elem .. "ResistMax"] = num(max)
			end
		end
	end
	-- What Pover shows: the average hit (attacks: the main hand's, before accuracy) and the skill's whole DPS.
	out.Hit = num(off.AverageHit) or num(off.MainHand and off.MainHand.AverageHit)
		or num(off.OffHand and off.OffHand.AverageHit) or num(off.AverageDamage)
	out.Dps = num(off.CombinedDPS) or num(off.TotalDPS)
	-- A skill that hits once per use: PoB's number is the damage of one use. Its DPS is that times uses per
	-- second (used back to back), so speed counts as it does for any other skill.
	if perUse() and out.Dps then
		out.PerUse = out.Dps
		out.Dps = num(out.Dps * (num(off.Speed) or 0))
	end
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
		local ids = arr()
		local buffs = arr()
		for _, activeSkill in ipairs(group.displaySkillList or { }) do
			local ok, name = pcall(build.calcsTab.calcs.getActiveSkillDisplayName, activeSkill)
			name = ok and clean(name) or ""
			-- A skill a support triggers can have no name (Charged Mark's): the gem that grants it.
			local effect = activeSkill.activeEffect
			if name == "" and effect then
				name = clean(effect.grantedEffect and effect.grantedEffect.name) or ""
				local src = effect.srcInstance
				if name == "" and src then
					name = clean(src.gemData and src.gemData.name or src.nameSpec) or ""
				end
			end
			skills[#skills + 1] = name ~= "" and name or "?"
			-- Its id: two skills of a group with one name ("Living Lightning", attack- and spell-triggered) differ in it.
			ids[#ids + 1] = effect and effect.grantedEffect and effect.grantedEffect.id or ""
			-- A buff, aura, banner or a skill that reserves spirit (a herald: its damage is the skill it triggers): shown
			-- faint in the main skill's list. Else a buff dealing no damage itself.
			local okb, b = pcall(function()
				local t = activeSkill.skillTypes or { }
				if t[SkillType.Persistent] or t[SkillType.HasReservation] or t[SkillType.Aura] or t[SkillType.Banner] then
					return true
				end
				return (t[SkillType.Buff] and not (t[SkillType.Attack] or t[SkillType.Damage] or t[SkillType.Spell])) and true or false
			end)
			buffs[#buffs + 1] = okb and b or false
		end
		if #skills > 0 then
			local supports, unknown = 0, 0
			for _, gem in ipairs(group.gemList or { }) do
				local effect = gem.gemData and gem.gemData.grantedEffect
				if effect and effect.support and gem.enabled ~= false then
					supports = supports + 1
				elseif not gem.gemData and gem.enabled ~= false and (gem.nameSpec or "") ~= "" then
					-- A gem this Path of Building doesn't know (renamed or removed): it adds nothing.
					unknown = unknown + 1
				end
			end
			-- The group faint when all its skills are.
			local buff = true
			for _, b in ipairs(buffs) do
				buff = buff and b
			end
			list[#list + 1] = obj({
				index = index,
				label = clean(group.displayLabel or group.label) or ("#" .. index),
				enabled = group.enabled ~= false,
				skills = skills,
				active = group.mainActiveSkill or 1,
				supports = supports,
				unknown = unknown,
				buff = buff,
				buffs = buffs,
				ids = ids,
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

-- An item made from its text. PoB 0.24 and later construct an object with the method named after its class
-- (new("Item"):Item(raw)) and refuse arguments to new(); earlier versions take them in new("Item", raw).
local function newItem(raw)
	local item = new("Item")
	if item.Item then
		return item:Item(raw)
	end
	return new("Item", raw)
end

-- PoB's trade search data (its trade category of a slot, its list of trade mods), loaded on first use.
local trade = { }
local function tradeData()
	if not trade.mods then
		local file = io.open("Data/QueryMods.lua", "r")
		if not file then
			error("this Path of Building has no trade mod list")
		end
		file:close()
		trade.helpers = LoadModule("Classes/TradeHelpers")
		trade.mods = LoadModule("Data/QueryMods.lua")
	end
	return trade
end

-- The weapon set in use: PoB's number (1 to 3), or its older switch to the second set.
local function activeWeaponSet()
	local set = build.itemsTab.activeItemSet
	return tonumber(set.weaponSet) or (set.useSecondWeaponSet and 2 or 1)
end

-- How many weapon sets the build can use: a third only with what grants one (an ascendancy passive), as PoB counts
-- them; two in a PoB before the third.
local function weaponSetCount()
	local items = build.itemsTab
	if not items.GetWeaponSetCount then
		return 2
	end
	local ok, count = pcall(items.GetWeaponSetCount, items)
	return ok and tonumber(count) or 2
end

-- Whether a slot is in use: the weapon set active, the slots the build shows.
local function slotActive(slot)
	return not slot.inactive
		and (not slot.weaponSet or slot.weaponSet == activeWeaponSet())
		and (slot.shown == nil or slot.shown == true or (type(slot.shown) == "function" and slot.shown()))
end

-- Whether a jewel is a radius jewel (Time-Lost): it rolls the radius mods, not the others.
local function radiusJewel(item)
	return item.jewelRadiusLabel ~= nil or (item.baseName or ""):find("^Time%-Lost") ~= nil
end

-- The slots an upgrade can be searched for: weapons, armour and jewellery worn, and the jewels socketed in the
-- tree that aren't unique, with their trade category.
local function gear()
	local list = arr()
	local ok, t = pcall(tradeData)
	if not ok then
		return list
	end
	local items = build.itemsTab
	pcall(items.UpdateSockets, items)
	for _, slot in ipairs(items.orderedSlots) do
		local name = slot.slotName
		local item = items.items[slot.selItemId]
		local jewel = name:find("^Jewel") ~= nil
		if item and slotActive(slot) and not name:find("Flask") and not name:find("Charm")
			and not (jewel and item.rarity == "UNIQUE") then
			local query, category = t.helpers.getTradeCategory(name, item)
			if query and category then
				list[#list + 1] = obj({
					slot = name,
					-- Jewel sockets are all called "Socket": a jewel goes by its name.
					label = clean(jewel and (item.title or item.name) or slot.label or name),
					item = clean(item.title or item.name),
					base = item.baseName,
					rarity = item.rarity,
					category = query,
					jewel = jewel,
				})
			end
		end
	end
	return list
end

-- An item's mod lines as PoB's tooltip shows them (the variant picked, rolls in their ranges), each with its kind.
local function modLines(item)
	local lines = arr()
	local kinds = {
		{ item.enchantModLines, "enchant" }, { item.runeModLines, "rune" }, { item.implicitModLines, "implicit" },
		{ item.explicitModLines, "explicit" },
	}
	for _, list in ipairs(kinds) do
		for _, modLine in ipairs(list[1] or { }) do
			local okCount, count = pcall(item.GetModLineVariantCount, item, modLine)
			if not okCount or count > 0 then
				local ok, text = pcall(itemLib.formatModLine, modLine)
				text = clean(ok and text or (not ok and modLine.line) or nil)
				if text and text ~= "" then
					local kind = list[2]
					local explicit = list[2] == "explicit"
					-- PoB doesn't calculate it: without PoB's note, a flag says so (the line keeps its kind).
					local unsupported = modLine.extra and true or nil
					if unsupported then
						text = text:gsub("%s*%(Not supported in PoB yet%)$", "")
					end
					if explicit then
						kind = (modLine.fractured and "fractured") or (modLine.desecrated and "desecrated")
							or (modLine.crafted and "crafted") or kind
					end
					-- An explicit line's side, when PoB knows it.
					local affix = explicit and ((modLine.prefix and "prefix") or (modLine.suffix and "suffix")) or nil
					for line in text:gmatch("[^\n]+") do
						lines[#lines + 1] = obj({
							text = line, kind = kind, explicit = explicit or nil, affix = affix, unsupported = unsupported,
						})
					end
				end
			end
		end
	end
	return lines
end

-- A weapon's own DPS as PoB's item tooltip has it (total, physical, elemental), from the hand it's in; nil for
-- what isn't a weapon.
local function weaponDps(item)
	local data = item.weaponData and (item.weaponData[1] or item.weaponData[2])
	local total = data and num(data.TotalDPS)
	if not total or total <= 0 then
		return nil
	end
	return obj({ total = total, physical = num(data.PhysicalDPS) or 0, elemental = num(data.ElementalDPS) or 0 })
end

-- Every item worn, for the Build page's inventory: every weapon set's, the equipment, flasks, charms, the jewels in
-- the tree and in items' own sockets. `active`: in use (the weapon set active, a socket the build has).
local function worn()
	local list = arr()
	local items = build.itemsTab
	pcall(items.UpdateSockets, items)
	for _, slot in ipairs(items.orderedSlots) do
		local name = slot.slotName
		local item = items.items[slot.selItemId]
		local shown = slot.shown == nil or slot.shown == true or (type(slot.shown) == "function" and slot.shown())
		-- Every weapon set; the other slots only when PoB shows them (an allocated socket, a third ring).
		local wanted = item and not slot.inactive and (shown or (slot.weaponSet and not name:find("Jewel Socket")))
		if wanted then
			local runes = arr()
			for i = 1, item.itemSocketCount or 0 do
				local rune = item.runes and item.runes[i]
				runes[i] = (type(rune) == "string" and rune ~= "None") and rune or ""
			end
			list[#list + 1] = obj({
				slot = name,
				name = clean(item.title or item.name),
				base = clean(item.baseName),
				rarity = item.rarity,
				lines = modLines(item),
				active = slotActive(slot),
				item_level = num(item.itemLevel),
				quality = num(item.quality),
				sockets = num(item.itemSocketCount),
				runes = runes,
				corrupted = item.corrupted and true or nil,
				dps = weaponDps(item),
			})
		end
	end
	return list
end

-- How many weapon sets the build uses: three when it has a third (an ascendancy passive grants it), two with weapons
-- in the second set or passives allocated for a weapon set, else one.
local function weaponSetsUsed()
	if weaponSetCount() >= 3 then
		return 3
	end
	local items = build.itemsTab
	for _, name in ipairs({ "Weapon 1 Swap", "Weapon 2 Swap" }) do
		local slot = items.slots[name]
		if slot and items.items[slot.selItemId] then
			return 2
		end
	end
	for _, node in pairs(build.spec and build.spec.allocNodes or { }) do
		if (node.allocMode or 0) ~= 0 then
			return 2
		end
	end
	return 1
end

-- The main skill's speed: attacks or casts.
local function speedKind()
	local player = env() and env().player
	local skill = player and player.mainSkill
	local flags = skill and skill.activeEffect and skill.activeEffect.statSet and skill.activeEffect.statSet.skillFlags
	if not flags then
		return nil
	end
	return (flags.attack and "attack") or (flags.spell and "spell") or nil
end

-- The main skill hits once per use (a travel skill like Whirling Blades): PoB shows its average damage, not a DPS.
perUse = function()
	local player = env() and env().player
	local skill = player and player.mainSkill
	local flags = skill and skill.activeEffect and skill.activeEffect.statSet and skill.activeEffect.statSet.skillFlags
	return flags and flags.showAverage and true or nil
end

-- ---------------------------------------------------------------- gems changed in Pover

-- Keeps the build's own gems (a copy of each, in each group of the skill set in use), once.
-- A group PoB makes for a skill an item or a passive grants (or a default attack): its first gem is that skill.
local function grantedGroup(group)
	return (group.source or group.sourceItem or group.sourceNode) and true or false
end

-- PoB keeps the gems after the first in a granted skill's group, and saves them with the build (PoB 0.26: the
-- skill sets that keep removed groups came with it). Before, it made those groups again on every calculation,
-- with the supports of the item's other groups.
local function keepsGrantedSupports()
	local tab = build.skillsTab
	local set = tab.skillSets and tab.skillSets[tab.activeSkillSetId]
	return set ~= nil and set.removedSocketGroupList ~= nil
end

local function keepGems()
	local list = build.skillsTab.socketGroupList
	if state.gems and state.gems.list == list then
		return
	end
	local kept = { list = list, groups = { } }
	for _, group in ipairs(list) do
		if not grantedGroup(group) or keepsGrantedSupports() then
			local gems = { }
			for i, gem in ipairs(group.gemList) do
				gems[i] = copyTable(gem, true)
			end
			kept.groups[#kept.groups + 1] = { group = group, gems = gems }
		end
	end
	state.gems = kept
end

-- A fresh copy of a group's own gems.
local function ownGems(kept)
	local list = { }
	for i, gem in ipairs(kept.gems) do
		list[i] = copyTable(gem, true)
	end
	return list
end

-- Puts the build's own gems back.
local function restoreGems()
	if not state.gems then
		return
	end
	for _, kept in ipairs(state.gems.groups) do
		kept.group.gemList = ownGems(kept)
		build.skillsTab:ProcessSocketGroup(kept.group)
	end
end

-- ---------------------------------------------------------------- passives changed in Pover

-- A tree's passives as PoB's undo keeps them (with the secondary ascendancy PoB's undo misses).
local function treeUndo(spec)
	local undo = spec:CreateUndoState()
	undo.secondaryAscendClassId = spec.curSecondaryAscendClassId
	return undo
end

-- Keeps the tree's own passives, once: what Pover's changes start from.
local function keepTree()
	if state.tree and state.tree.spec == build.spec then
		return
	end
	state.tree = { spec = build.spec, undo = treeUndo(build.spec) }
end

local function importTree(undo)
	state.tree.spec:ImportFromNodeList(nil, undo.classId, undo.ascendClassId, undo.secondaryAscendClassId,
		undo.hashList, undo.weaponSets, copyTable(undo.hashOverrides, true), undo.masteryEffects)
end

-- Puts the tree's own passives back.
local function restoreTree()
	if state.tree then
		importTree(state.tree.undo)
	end
end

-- ---------------------------------------------------------------- items changed in Pover

-- The items as they are: each item by id, their order, and each slot's item (of the item set active).
local function itemsNow()
	local tab = build.itemsTab
	local now = { tab = tab, set = tab.activeItemSetId, items = { }, order = copyTable(tab.itemOrderList), slots = { } }
	for id, item in pairs(tab.items) do
		now.items[id] = item
	end
	for name, slot in pairs(tab.slots) do
		now.slots[name] = slot.selItemId
	end
	return now
end

-- Keeps the build's own items, once: what Pover's changes start from.
local function keepItems()
	local tab = build.itemsTab
	if state.items and state.items.tab == tab and state.items.set == tab.activeItemSetId then
		return
	end
	state.items = itemsNow()
end

-- Puts items back as `kept` has them (without calculating).
local function putItems(kept)
	if not kept then
		return
	end
	local tab = build.itemsTab
	for id in pairs(tab.items) do
		if not kept.items[id] then
			tab.items[id] = nil
		end
	end
	for id, item in pairs(kept.items) do
		tab.items[id] = item
	end
	tab.itemOrderList = copyTable(kept.order)
	for name, id in pairs(kept.slots) do
		local slot = tab.slots[name]
		if slot and slot.selItemId ~= id then
			slot:SetSelItemId(id)
		end
	end
	tab:PopulateSlots()
end

-- Each item set's weapon set, as the build's file has it.
local function keepWeaponSets()
	state.weaponSets = { }
	for id, set in pairs(build.itemsTab.itemSets or { }) do
		state.weaponSets[id] = { set.weaponSet, set.useSecondWeaponSet }
	end
end

-- `fn(calcFunc)` run on the build without Pover's changes (its own gems, passives and items), which are put back
-- after.
local function withOwn(fn)
	local liveItems
	if state.itemsEdited and state.items then
		liveItems = itemsNow()
		putItems(state.items)
	end
	local liveGems = { }
	if state.edited and state.gems then
		for i, kept in ipairs(state.gems.groups) do
			liveGems[i] = kept.group.gemList
			kept.group.gemList = ownGems(kept)
			build.skillsTab:ProcessSocketGroup(kept.group)
		end
	end
	local liveTree
	if state.treeEdited and state.tree then
		liveTree = treeUndo(state.tree.spec)
		importTree(state.tree.undo)
	end
	local calcFunc = build.calcsTab:GetMiscCalculator()
	local ok, result = pcall(fn, calcFunc)
	if liveTree then
		importTree(liveTree)
	end
	for i, kept in ipairs(state.gems and state.gems.groups or { }) do
		if liveGems[i] then
			kept.group.gemList = liveGems[i]
		end
	end
	if liveItems then
		putItems(liveItems)
	end
	if not ok then
		error(result, 0)
	end
	return result
end

local function summary()
	-- Changed without calculating yet (plan_passives): calculated now.
	if build.buildFlag then
		recalc()
	end
	local stats = obj()
	-- With gems, passives or items changed in Pover: the build's own numbers too.
	local original = ((state.edited and state.gems) or (state.treeEdited and state.tree)
		or (state.itemsEdited and state.items)) and obj() or nil
	for _, context in ipairs(contexts()) do
		setContext(context)
		stats[context] = pick(build.calcsTab.mainOutput)
		if original then
			-- The same until another pick: Pover's changes don't change them.
			state.own = state.own or { }
			if state.own[context] == nil then
				local ok, own = pcall(withOwn, function(calcFunc)
					return pick(calcFunc(nil, true))
				end)
				state.own[context] = ok and own or false
			end
			original[context] = state.own[context] or nil
		end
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
		gear = gear(),
		worn = worn(),
		weapon_set = activeWeaponSet(),
		weapon_sets = weaponSetsUsed(),
		speed_kind = speedKind(),
		per_use = perUse(),
		boss_kind = state.boss,
		map = stats.map,
		boss = stats.boss,
		original = original,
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
	state.gems = nil
	state.edited = false
	state.tree = nil
	state.treeEdited = false
	state.items = nil
	state.itemsEdited = false
	state.own = nil
	keepWeaponSets()
	-- The tab PoB opens the build on, for a build code.
	state.viewMode = p.xml:match('<Build%s[^>]-viewMode="([^"]*)"')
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
-- The loadout, sets and main skill picked (the boss is Pover's own).
local function applySelection(p)
	-- Another skill set: the gems changed in Pover are dropped (Pover drops them too).
	if (p.loadout or p.skill_set) and state.gems then
		restoreGems()
		state.gems = nil
		state.edited = false
	end
	-- Another tree: the passives changed are dropped too.
	if (p.loadout or p.spec) and state.tree then
		restoreTree()
		state.tree = nil
		state.treeEdited = false
	end
	-- Another item set: the items changed too.
	if (p.loadout or p.item_set) and state.items then
		putItems(state.items)
		state.items = nil
		state.itemsEdited = false
		build.buildFlag = true
	end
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
	-- The character's level (a guide's step opened at its levels).
	local level = tonumber(p.level)
	if level and level >= 1 and level <= 100 and level == math.floor(level) and build.characterLevel ~= level then
		build.characterLevel = level
		build.characterLevelAutoMode = false
		-- The resistance penalty of that level (poe2db's table), not PoB's endgame default: a levelling step's
		-- resistances as the game shows them then.
		local penalty = 0
		for _, step in ipairs({ { 16, -10 }, { 33, -20 }, { 45, -30 }, { 54, -40 }, { 60, -50 }, { 65, -60 } }) do
			if level >= step[1] then
				penalty = step[2]
			end
		end
		local config = build.configTab
		config.input.resistancePenalty = penalty
		local control = config.varControls and config.varControls.resistancePenalty
		if control then
			control:SelByValue(penalty, "val")
		end
		config:BuildModList()
		build.buildFlag = true
	end
	local wanted = tonumber(p.weapon_set)
	if wanted and wanted >= 1 and wanted <= weaponSetCount() and wanted == math.floor(wanted) then
		local items = build.itemsTab
		if activeWeaponSet() ~= wanted then
			if items.activeItemSet.weaponSet ~= nil then
				items.activeItemSet.weaponSet = wanted
			else
				items.activeItemSet.useSecondWeaponSet = wanted == 2
			end
			-- As PoB's own switch: a main skill a weapon of the other set grants moves to one of this set's.
			local main = build.skillsTab.socketGroupList[build.mainSocketGroup]
			local mainSlot = main and main.slot and items.slots[main.slot]
			if mainSlot and mainSlot.weaponSet and mainSlot.weaponSet ~= wanted then
				for index, group in ipairs(build.skillsTab.socketGroupList) do
					local slot = group.slot and items.slots[group.slot]
					if slot and slot.weaponSet == wanted then
						build.mainSocketGroup = index
						break
					end
				end
			end
			build.buildFlag = true
		end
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
end

function commands.set(p)
	needBuild()
	applySelection(p)
	if BOSS_KINDS[p.boss] then
		state.boss = p.boss
	end
	-- Recalculate in both contexts from here.
	state.context = nil
	state.own = nil
	recalc()
	return summary()
end

local function parseItem(text)
	if type(text) ~= "string" or text == "" then
		error("no item text")
	end
	local item = newItem((text:gsub("\r\n", "\n")))
	if not item.base then
		error("Path of Building could not read this item")
	end
	return item
end

-- An item change: { slot, raw?, rarity?, explicits?, quality?, sockets?, runes? }. The item in `slot` (or `raw`, an
-- item's text, as the game copies it or as PoB keeps it) with its explicit lines ({ text, fractured, desecrated,
-- crafted }), rarity, quality, socket count and the augments in them (names; "" for none) as given, in its place: the
-- same item id, so every set with that item has it.
local function applyItemEdit(e)
	local tab = build.itemsTab
	local slot = type(e.slot) == "string" and tab.slots[e.slot]
	if not slot then
		error("no slot " .. tostring(e.slot))
	end
	local current = tab.items[slot.selItemId]
	local item
	if type(e.raw) == "string" and e.raw ~= "" then
		item = parseItem(e.raw)
	elseif current then
		item = newItem(current:BuildRaw())
	else
		error("nothing in " .. e.slot)
	end
	if type(e.explicits) == "table" then
		local lines = { }
		for _, l in ipairs(e.explicits) do
			if type(l) == "table" and type(l.text) == "string" and l.text ~= "" then
				lines[#lines + 1] = {
					line = l.text, fractured = l.fractured or nil, desecrated = l.desecrated or nil, crafted = l.crafted or nil,
				}
			end
		end
		item.explicitModLines = lines
		-- A magic item's name comes from its affixes: those may be gone.
		item.namePrefix, item.nameSuffix = nil, nil
	end
	if type(e.rarity) == "string" and e.rarity ~= "" and e.rarity ~= item.rarity then
		-- A rare item has a name line above its base; a normal or magic one only its base.
		item.rarity = e.rarity
		if e.rarity == "RARE" then
			item.title = item.title or item.baseName
		else
			item.title = nil
		end
		item.namePrefix, item.nameSuffix = nil, nil
	end
	if num(e.quality) then
		item.quality = math.floor(e.quality)
	end
	local runes = num(e.sockets) or type(e.runes) == "table"
	if num(e.sockets) then
		item.itemSocketCount = math.floor(e.sockets)
	end
	if type(e.runes) == "table" then
		item.runes = { }
		for i, name in ipairs(e.runes) do
			item.runes[i] = (type(name) == "string" and name ~= "") and name or "None"
		end
	end
	if runes then
		item:UpdateRunes()
	end
	item:BuildAndParseRaw()
	if not tab:IsItemValidForSlot(item, e.slot) then
		error("this item doesn't go in " .. e.slot)
	end
	if current then
		item.id = current.id
		tab:AddItem(item, true)
	elseif slot.nodeId then
		error("nothing in " .. e.slot)
	else
		tab:AddItem(item, true)
		slot:SetSelItemId(item.id)
	end
end

-- The build's own items with these changes, in order (none: as the build has them). Nothing is saved.
function commands.items(p)
	needBuild()
	local edits = type(p.edits) == "table" and p.edits or { }
	keepItems()
	putItems(state.items)
	local ok, err = pcall(function()
		for _, e in ipairs(edits) do
			applyItemEdit(e)
		end
	end)
	if not ok then
		putItems(state.items)
	end
	build.itemsTab:PopulateSlots()
	state.itemsEdited = ok and #edits > 0
	recalc()
	if not ok then
		error(err, 0)
	end
	return summary()
end

-- The item in every slot it fits (or only in `slot`), as PoB's item tooltip does it.
function commands.compare(p)
	needBuild()
	local item = parseItem(p.item)
	local items = build.itemsTab
	items:UpdateSockets()
	local slots = { }
	for _, slot in ipairs(items.orderedSlots) do
		local fits = items:IsItemValidForSlot(item, slot.slotName) and slotActive(slot)
			and (not p.slot or p.slot == slot.slotName)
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

-- What an upgrade should improve, as PoB's stat weights (its trade query generator's), each counted as damage or
-- defence. "balanced" is PoB's default: full DPS, and half as much the effective hit pool.
local FOCUS = {
	balanced = { { stat = "FullDPS", weightMult = 1.0 }, { stat = "TotalEHP", weightMult = 0.5, defence = true } },
	damage = { { stat = "FullDPS", weightMult = 1.0 } },
	speed = { { stat = "Speed", weightMult = 1.0 } },
	crit = { { stat = "CritChance", weightMult = 1.0 }, { stat = "CritMultiplier", weightMult = 1.0 } },
	defence = { { stat = "TotalEHP", weightMult = 1.0, defence = true } },
}

local function ratio(baseOutput, newOutput, stats)
	local before, after = 0, 0
	for _, stat in ipairs(stats) do
		before = before + data.powerStatList.GetFromOutput(baseOutput, stat, true)
		after = after + data.powerStatList.GetFromOutput(newOutput, stat, true)
	end
	if before == math.huge then
		return 0
	elseif after == math.huge then
		return data.misc.maxStatIncrease
	end
	return math.min(after / (before ~= 0 and before or 1), data.misc.maxStatIncrease)
end

-- PoB's weighting of an output against the base one (the sum of the weights when equal), in thousandths, for
-- what an upgrade should improve (`weights`, PoB's default when none); and its two parts, damage and defence.
local function weighted(baseOutput, newOutput, weights)
	local offence, defence = 0, 0
	for _, weight in ipairs(weights or FOCUS.balanced) do
		local r
		-- No Full DPS (no skill is in it, or not calculated): the main skill's damage, as PoB does.
		if weight.stat == "FullDPS" and not ((baseOutput.FullDPS or 0) > 0 and newOutput.FullDPS) then
			r = ratio(baseOutput, newOutput, { { stat = "TotalDPS" }, { stat = "TotalDotDPS" }, { stat = "CombinedDPS" } })
		else
			r = ratio(baseOutput, newOutput, { weight })
		end
		if weight.defence then
			defence = defence + r * weight.weightMult * 1000
		else
			offence = offence + r * weight.weightMult * 1000
		end
	end
	return offence + defence, offence, defence
end

-- A trade mod's text with a roll, the way PoB's trade query generator writes it for its test item.
local function modLine(entry, value)
	local special = entry.specialCaseData or { }
	local line
	if (value == 1 or value == -1) and special.overrideModLineSingular then
		line = special.overrideModLineSingular
	elseif value ~= 1 and value ~= -1 and special.overrideModLinePlural then
		line = special.overrideModLinePlural
	elseif special.overrideModLine then
		line = special.overrideModLine
	else
		line = entry.tradeMod.text
	end
	if line:find("+#", 1, true) then
		line = line:gsub("#", tostring(value))
	elseif entry.usePositiveSign then
		line = line:gsub("#", "+" .. tostring(value))
	else
		line = line:gsub("+?#", tostring(value))
	end
	return (line:gsub("%(Local%)", ""))
end

local DEFENCES = { Armour = "Armour", Evasion = "Evasion", ["Energy Shield"] = "EnergyShield" }

-- Whether a base can have a mod: armour pieces roll only the defences their base has ("#% increased Armour and
-- Evasion" on an evasion and energy shield base can't be).
local function fitsBase(text, base)
	local armour = base and base.armour
	if not armour then
		return true
	end
	local what = text:match("^#%% increased (.+)$") or text:match("^%+?# to (.+)$")
	if not what then
		return true
	end
	what = what:gsub(" %(Local%)$", ""):gsub("^maximum ", ""):gsub("Evasion Rating", "Evasion")
	what = what:gsub(" and ", ", ")
	for part in what:gmatch("[^,]+") do
		local key = DEFENCES[part:match("^%s*(.-)%s*$")]
		if not key then
			return true
		end
		if not armour[key] then
			return false
		end
	end
	return true
end

-- What each explicit trade mod the slot can roll would add to the build, against the boss: PoB's own way (its
-- trade query generator). Each mod, at a middling roll, goes alone on a rare of the base worn, in place of the
-- item worn; its gain is PoB's trade weighting (1000 = twice as good), split in damage and defence. The mods
-- that help, best first, and the same for the mods of the item worn.
function commands.weights(p)
	needBuild()
	local t = tradeData()
	local items = build.itemsTab
	local slot = items.slots[p.slot]
	local current = slot and items.items[slot.selItemId]
	if not current then
		error("nothing worn in " .. tostring(p.slot))
	end
	local query, category = t.helpers.getTradeCategory(slot.slotName, current)
	if not query or not category then
		error("Pover can't search upgrades for this slot")
	end
	local raw = "Rarity: RARE\nStat Tester\n" .. current.baseName
	if category == "Jewel" then
		-- Radius jewels are weighed on the radius mods, in the same radius; the others on the jewel mods.
		if radiusJewel(current) then
			category = "RadiusJewel"
			raw = raw .. "\nRadius: " .. (current.jewelRadiusLabel or "Small") .. "\nImplicits: 0"
		else
			category = "BaseJewel"
		end
	end
	setContext("boss")
	local weights = FOCUS[p.focus or "balanced"] or FOCUS.balanced
	local tester = newItem(raw)
	local calcFunc, baseOutput = build.calcsTab:GetMiscCalculator()
	local blank, blankOffence, blankDefence =
		weighted(baseOutput, calcFunc({ repSlotName = slot.slotName, repItem = tester }), weights)
	local quality = main and main.defaultItemAffixQuality or 0.5
	local mods = { }
	local seen = { }
	for _, entry in pairs(t.mods.Explicit or { }) do
		local range = entry[category]
		local id = entry.tradeMod and entry.tradeMod.id
		if range and id and not seen[id] then
			seen[id] = true
			local value = math.ceil((range.max - range.min) * quality + range.min)
			if value > 0 and fitsBase(entry.tradeMod.text or "", current.base) then
				tester.explicitModLines[1] = { line = modLine(entry, value), custom = true }
				tester:BuildAndParseRaw()
				local output = calcFunc({ repSlotName = slot.slotName, repItem = tester })
				local total, offence, defence = weighted(baseOutput, output, weights)
				local gain = total - blank
				if gain > 0.01 then
					mods[#mods + 1] = {
						id = id,
						text = clean(entry.tradeMod.text),
						value = value,
						gain = gain,
						offence = num(offence - blankOffence),
						defence = num(defence - blankDefence),
					}
				end
			end
		end
	end
	table.sort(mods, function(a, b)
		if a.gain == b.gain then
			return a.gain / a.value > b.gain / b.value
		end
		return a.gain > b.gain
	end)
	local list = arr()
	for i = 1, math.min(#mods, 40) do
		list[i] = obj(mods[i])
	end
	-- The mods of the item worn on the same rare, weighed the same way: what an upgrade has to beat.
	tester.explicitModLines = { }
	for _, line in ipairs(current.explicitModLines or { }) do
		tester.explicitModLines[#tester.explicitModLines + 1] = line
	end
	for _, line in ipairs(current.implicitModLines or { }) do
		tester.explicitModLines[#tester.explicitModLines + 1] = line
	end
	tester:BuildAndParseRaw()
	local worn, wornOffence, wornDefence =
		weighted(baseOutput, calcFunc({ repSlotName = slot.slotName, repItem = tester }), weights)
	return obj({
		slot = slot.slotName,
		label = clean(slot.label or slot.slotName),
		category = query,
		item = clean(current.title or current.name),
		mods = list,
		current_gain = num(worn - blank),
		current_offence = num(wornOffence - blankOffence),
		current_defence = num(wornDefence - blankDefence),
	})
end

-- How much each of an item's lines (p.lines, one modifier each; several lines of one modifier joined with a line
-- break) adds to the build, alone on a blank rare of the item's base (p.base) in the first slot it fits, against
-- the boss: PoB's trade weighting, as the upgrade search weighs mods (1000 = twice as good). The price check
-- starts with the lines that matter to the build.
function commands.lines(p)
	needBuild()
	if type(p.base) ~= "string" or p.base == "" then
		error("no item base")
	end
	local items = build.itemsTab
	local tester = newItem("Rarity: RARE\nStat Tester\n" .. p.base)
	if not tester.base then
		error("Path of Building doesn't know the base " .. p.base)
	end
	local slotName
	for _, slot in ipairs(items.orderedSlots) do
		if items:IsItemValidForSlot(tester, slot.slotName) and slotActive(slot) then
			slotName = slot.slotName
			break
		end
	end
	if not slotName then
		error("no slot of the build takes " .. p.base)
	end
	setContext("boss")
	local calcFunc, baseOutput = build.calcsTab:GetMiscCalculator()
	local blank = weighted(baseOutput, calcFunc({ repSlotName = slotName, repItem = tester }))
	local gains = arr()
	for i, text in ipairs(p.lines or { }) do
		tester.explicitModLines = { }
		for line in tostring(text):gmatch("[^\n]+") do
			tester.explicitModLines[#tester.explicitModLines + 1] = { line = line, custom = true }
		end
		tester:BuildAndParseRaw()
		local total = weighted(baseOutput, calcFunc({ repSlotName = slotName, repItem = tester }))
		gains[i] = num(total - blank) or 0
	end
	return obj({ slot = slotName, gains = gains })
end

-- A character from pathofexile.com imported into a build (p.xml, or a new build), as PoB's Import/Export tab does
-- it with its default options: passive tree and jewels, then items and skills, the jewels, equipment and skills
-- there before replaced; into the sets picked in Pover (p.selection), which the build is saved with. Answers the
-- build's XML; Pover saves it. The build is then no longer the one Pover loaded.
function commands.import(p)
	local char = p.character
	if type(char) ~= "table" or type(char.name) ~= "string" or type(char.passives) ~= "table" then
		error("no character to import")
	end
	state.loaded = false
	state.context = nil
	state.gems = nil
	state.edited = false
	state.tree = nil
	state.treeEdited = false
	state.items = nil
	state.itemsEdited = false
	state.own = nil
	local xml = type(p.xml) == "string" and p.xml ~= "" and p.xml or nil
	loadBuildFromXML(xml, p.name or char.name)
	local tab = build.importTab
	if not tab then
		error("Path of Building could not open the build")
	end
	-- Into the sets and main skill Pover shows, which the build is saved with.
	if type(p.selection) == "table" then
		local ok, err = pcall(applySelection, p.selection)
		if not ok then
			io.stderr:write("import: selection not applied: ", tostring(err), "\n")
		end
		settle()
	end
	tab.controls.charImportTreeClearJewels.state = true
	tab.controls.charImportItemsClearItems.state = true
	tab.controls.charImportItemsClearSkills.state = true
	tab.controls.charImportItemsIgnoreWeaponSwap.state = false
	-- What PoB notes when it downloads the character: the build is that character's from now on.
	tab.lastRealm = "PoE2"
	tab.lastCharacterHash = common.sha1(char.name)
	tab.lastLeague = char.league or tab.lastLeague
	char.jewels = char.jewels or { }
	char.equipment = char.equipment or { }
	char.skills = char.skills or { }
	tab:ImportPassiveTreeAndJewels(char)
	tab:ImportItemsAndSkills(char)
	settle()
	-- The tab PoB opens the build on, as it was (Pover shows PoB's notes tab meanwhile, the cheapest to draw).
	build.viewMode = xml and xml:match('<Build%s[^>]-viewMode="([^"]*)"') or "TREE"
	local saved = build:SaveDB(p.name or char.name)
	if type(saved) ~= "string" or saved == "" then
		error("Path of Building could not save the build")
	end
	return obj({ xml = saved })
end

-- PoB's names for the game's class names in the character list ("Witch1" is an Infernalist).
function commands.classes(p)
	local tree = main:LoadTree(latestTreeVersion)
	local out = obj()
	for _, name in ipairs(p.names or { }) do
		local known = tree and tree.internalAscendNameMap and tree.internalAscendNameMap[name]
		out[name] = known and known.ascendClass and known.ascendClass.name or name
	end
	return out
end

-- ---------------------------------------------------------------- gem commands

-- Whether Pover can change a group's gems: not one that takes no supports, nor a granted skill's group where PoB
-- makes it again on every calculation. In a granted skill's group, all but the first gem (the skill).
local function groupEditable(group)
	return not group.noSupports and (not grantedGroup(group) or keepsGrantedSupports())
end

-- A group whose gem `gem` (from 1) Pover can change.
local function editGroup(p, gem)
	local group = build.skillsTab.socketGroupList[tonumber(p.group) or 0]
	if not group then
		error("no skill group " .. tostring(p.group))
	end
	if not groupEditable(group) or (gem == 1 and grantedGroup(group)) then
		error("this skill's gems can't be changed")
	end
	return group
end

local function newGem()
	return {
		nameSpec = "", level = 1, quality = 0, enabled = true, enableGlobal1 = true, enableGlobal2 = true, count = 1,
		corrupted = false, corruptLevel = 0,
	}
end

-- One change: { kind = "support", group, gem, id } puts a support gem (PoB's gem id) in place of gem `gem` (from 1)
-- or after the last; "remove" takes gem `gem` out; "level" and "quality" set a gem's (`value`).
local function applyEdit(e)
	local index = tonumber(e.gem) or 0
	local group = editGroup(e, index)
	local list = group.gemList
	local tab = build.skillsTab
	if e.kind == "support" then
		local gemData = build.data.gems[e.id]
		if not gemData or not gemData.grantedEffect or not gemData.grantedEffect.support then
			error("no support gem " .. tostring(e.id))
		end
		local gem = list[index]
		if not gem then
			gem = newGem()
			list[#list + 1] = gem
		end
		gem.gemId = e.id
		gem.skillId = nil
		gem.nameSpec = gemData.name
		gem.enabled = true
		tab:ProcessSocketGroup(group)
		gem.level = tab:ProcessGemLevel(gem.gemData)
		gem.naturalMaxLevel = gem.level
	elseif e.kind == "remove" then
		if list[index] then
			table.remove(list, index)
		end
	elseif e.kind == "level" or e.kind == "quality" then
		local gem = list[index]
		if not gem then
			error("no gem " .. tostring(e.gem))
		end
		local floor = e.kind == "level" and 1 or 0
		gem[e.kind] = math.max(floor, math.floor(tonumber(e.value) or floor))
		tab:ProcessSocketGroup(group)
	else
		error("unknown gem change " .. tostring(e.kind))
	end
end

-- The build's own gems with Pover's changes (p.edits, in order; none: the build's own), and the new numbers. A
-- change that fails leaves the build's own gems.
function commands.gems(p)
	needBuild()
	local edits = type(p.edits) == "table" and p.edits or { }
	keepGems()
	restoreGems()
	local ok, err = pcall(function()
		for _, e in ipairs(edits) do
			applyEdit(e)
		end
	end)
	if not ok then
		restoreGems()
	end
	state.edited = ok and #edits > 0
	-- The enemy stays: one calculation in the context it is set up for.
	recalc()
	if not ok then
		error(err, 0)
	end
	return summary()
end

local function gemColor(gemData)
	local color = gemData and gemData.grantedEffect and gemData.grantedEffect.color
	return (color == 1 and "str") or (color == 2 and "dex") or (color == 3 and "int") or nil
end

-- One group's gems (p.group, else the main skill's), and what each support adds to the main skill: its boss DPS
-- and map DPS without it (DPS on maps too: a support of speed adds nothing to a hit).
function commands.skill(p)
	needBuild()
	local index = tonumber(p.group) or build.mainSocketGroup
	local group = build.skillsTab.socketGroupList[index]
	if not group then
		error("no skill group " .. tostring(p.group))
	end
	local gems = arr()
	local supports = { }
	for i, gem in ipairs(group.gemList) do
		local data = gem.gemData
		local effect = (data and data.grantedEffect) or gem.grantedEffect
		local support = effect and effect.support and true or false
		gems[#gems + 1] = obj({
			index = i,
			id = gem.gemId,
			name = clean((data and data.name) or gem.nameSpec) or "?",
			support = support,
			enabled = gem.enabled ~= false,
			level = num(gem.level),
			max_level = num(data and data.naturalMaxLevel),
			quality = num(gem.quality) or 0,
			color = gemColor(data),
			lineage = effect and effect.isLineage and true or false,
			-- The skill of a granted skill's group: PoB sets its level from the item or passive.
			granted = (i == 1 and grantedGroup(group)) and (group.sourceNode and "passive" or "item") or nil,
		})
		if support and gem.enabled ~= false then
			supports[#supports + 1] = { gem = gem, out = gems[#gems] }
		end
	end
	for _, context in ipairs(contexts()) do
		setContext(context)
		local calcFunc, base = build.calcsTab:GetMiscCalculator()
		local key = "Dps"
		local before = pick(base)[key]
		for _, s in ipairs(supports) do
			s.gem.enabled = false
			local ok, out = pcall(calcFunc, nil, false, FAST)
			s.gem.enabled = true
			if ok then
				s.out[context == "map" and "adds_map" or "adds_dps"] = pct(pick(out)[key], before)
			end
		end
	end
	return obj({
		group = index,
		label = clean(group.displayLabel or group.label) or "",
		editable = groupEditable(group),
		no_supports = group.noSupports and true or false,
		gems = gems,
	})
end

-- "Brutality" for "Brutality III".
local function gemBase(name)
	return (name:gsub("%s+[IVX]+$", ""))
end

-- The supports that could go in a group in place of gem p.gem (or after the last), ranked by the main skill's DPS
-- against the boss: each the best tier the character's level allows, none of a kind the group already has.
function commands.supports(p)
	needBuild()
	local tab = build.skillsTab
	local group = editGroup(p)
	local list = group.gemList
	local index = math.min(math.max(tonumber(p.gem) or (#list + 1), 1), #list + 1)
	editGroup(p, index)
	local current = list[index]
	local skills = group.displaySkillList or { }
	if not skills[1] then
		error("this group has no skill to support")
	end
	local kind = function(data)
		return data.gemFamily or data.name
	end
	local taken = { }
	for i, gem in ipairs(list) do
		if i ~= index and gem.gemData then
			taken[kind(gem.gemData)] = true
		end
	end
	-- The other groups a kind of support is in.
	local elsewhere = { }
	for _, other in ipairs(tab.socketGroupList) do
		if other ~= group then
			for _, gem in ipairs(other.gemList) do
				local data = gem.gemData
				if data and data.grantedEffect and data.grantedEffect.support and not elsewhere[kind(data)] then
					elsewhere[kind(data)] = clean(other.displayLabel or other.label)
				end
			end
		end
	end
	local level = build.characterLevel or 100
	-- The gem there now, and its lower tiers, change nothing for the better: only higher tiers are listed.
	local now = current and current.gemData
	local nowKey = now and (kind(now) .. "|" .. gemBase(now.name))
	local best = { }
	for id, data in pairs(build.data.gems) do
		local effect = data.grantedEffect
		if effect and effect.support and not effect.legacy and not taken[kind(data)] then
			local first = effect.levels and effect.levels[1]
			if not first or (first.levelRequirement or 1) <= level then
				local fits = false
				for _, skill in ipairs(skills) do
					if calcLib.canGrantedEffectSupportActiveSkill(effect, skill) then
						fits = true
						break
					end
				end
				local key = kind(data) .. "|" .. gemBase(data.name)
				fits = fits and not (key == nowKey and (data.Tier or 0) <= (now.Tier or 0))
				if fits and (not best[key] or (data.Tier or 0) > (best[key].data.Tier or 0)) then
					best[key] = { id = id, data = data }
				end
			end
		end
	end
	setContext("boss")
	local calcFunc, base = build.calcsTab:GetMiscCalculator()
	local before = pick(base).Dps
	local saved = current and copyTable(current, true)
	local trial = current or newGem()
	list[index] = trial
	local found = { }
	local ok, err = pcall(function()
		for _, c in pairs(best) do
			trial.gemId = c.id
			trial.gemData = c.data
			trial.level = tab:ProcessGemLevel(c.data)
			trial.enabled = true
			trial.displayEffect = nil
			local dps = pick(calcFunc(nil, false, FAST)).Dps
			found[#found + 1] = {
				id = c.id,
				name = clean(c.data.name),
				dps = dps,
				change = pct(before, dps),
				color = gemColor(c.data),
				lineage = c.data.grantedEffect.isLineage and true or false,
				elsewhere = elsewhere[kind(c.data)],
			}
		end
	end)
	-- The gem as it was.
	if current then
		for k in pairs(current) do
			current[k] = nil
		end
		for k, v in pairs(saved) do
			current[k] = v
		end
	else
		list[index] = nil
	end
	if not ok then
		error(err, 0)
	end
	table.sort(found, function(a, b)
		local x, y = a.change or 0, b.change or 0
		if x ~= y then
			return x > y
		end
		return a.name < b.name
	end)
	local choices = arr()
	for i, c in ipairs(found) do
		choices[i] = obj(c)
	end
	return obj({
		group = tonumber(p.group),
		gem = index,
		current = current and clean(current.gemData and current.gemData.name or current.nameSpec) or nil,
		dps = before,
		choices = choices,
	})
end

-- A gem change (p.edit) tried without keeping it: the numbers before and after, as an item's comparison.
function commands.try_gems(p)
	needBuild()
	local e = p.edit
	if type(e) ~= "table" then
		error("no gem change")
	end
	local group = editGroup(e)
	local saved = { }
	for i, gem in ipairs(group.gemList) do
		saved[i] = { gem = gem, fields = copyTable(gem, true) }
	end
	local function putBack()
		local list = { }
		for i, s in ipairs(saved) do
			for k in pairs(s.gem) do
				s.gem[k] = nil
			end
			for k, v in pairs(s.fields) do
				s.gem[k] = v
			end
			list[i] = s.gem
		end
		group.gemList = list
		build.skillsTab:ProcessSocketGroup(group)
	end
	local result = obj({ slot = "", label = clean(group.displayLabel or group.label) or "" })
	for _, context in ipairs(contexts()) do
		setContext(context)
		local calcFunc, calcBase = build.calcsTab:GetMiscCalculator()
		local ok, output = pcall(function()
			applyEdit(e)
			return calcFunc(nil, true)
		end)
		putBack()
		if not ok then
			error(output, 0)
		end
		result[context] = obj({ before = pick(calcBase), after = pick(output) })
		result[context .. "_changes"] = changes(calcBase, output)
	end
	return result
end

-- ---------------------------------------------------------------- passive tree commands

-- PoB's passive kinds, as Pover draws them (the rest, like the art in the middle of groups, isn't drawn).
local NODE_KINDS = {
	Normal = "normal", Notable = "notable", Keystone = "keystone", Socket = "socket", ClassStart = "class",
	AscendClassStart = "ascendancy_start",
}
-- An attribute passive's choices, in PoB's order.
local ATTRIBUTES = { str = 1, dex = 2, int = 3 }
-- The sheets of pictures in PoB's TreeData folder Pover draws from: passive icons, frames and jewels (the others hold
-- backgrounds and effects). Up to the 0_5 tree, DDS texture arrays ("skills_64_64_BC1.dds.zst"); from 1_0, WebP
-- pictures ("skills.webp", "frame.webp").
local ART_SHEETS = { "^skills", "^group%-background", "^jewel%-sockets", "^frame" }
-- The passive kinds drawn with an icon.
local ICONS = { Normal = true, Notable = true, Keystone = true }

-- A passive's frames (not allocated, on the way to a passive, allocated), as PoB draws them.
local function nodeFrames(tree, node)
	if node.type == "AscendClassStart" then
		local name = "AscendancyMiddle"
		if node.ascendancyName and tree.secondaryAscendNameMap and tree.secondaryAscendNameMap[node.ascendancyName] then
			name = "Azmeri" .. name
		end
		return arr({ name, name, name })
	end
	local o = node.overlay
	if type(o) == "table" and type(o.unalloc) == "string" then
		return arr({ o.unalloc, o.path or o.unalloc, o.alloc or o.unalloc })
	end
end

-- Where each picture is, by sheet: a DDS sheet's layer (from 1), or { x, y, width, height, layer } for a part of the
-- layer; a WebP sheet's part, as { x, y, width, height, 1 }.
local function artSheets(tree)
	local sheets = obj()
	local function wanted(file)
		for _, pattern in ipairs(ART_SHEETS) do
			if file:match(pattern) then
				return true
			end
		end
	end
	for file, names in pairs(tree.ddsCoords or { }) do
		if wanted(file) then
			local list = obj()
			for name, place in pairs(names) do
				if type(place) == "table" then
					list[name] = arr({ place[1], place[2], place[3], place[4], place[5] })
				elseif type(place) == "number" then
					list[name] = place
				end
			end
			sheets[file] = list
		end
	end
	for file, names in pairs(tree.spriteCoords or { }) do
		if wanted(file) then
			local list = obj()
			for name, c in pairs(names) do
				list[name] = arr({ c.x, c.y, c.w, c.h, 1 })
			end
			sheets[file] = list
		end
	end
	return sheets
end

local function lines(list)
	local out = arr()
	for _, line in ipairs(list or { }) do
		out[#out + 1] = clean(line)
	end
	return out
end

-- The tree's ascendancies: class and place in it (PoB's ids), the name its passives go by, the game's id.
local function ascendancyList(tree)
	local list = arr()
	for classId, class in pairs(tree.classes or { }) do
		for ascendId, a in pairs(class.classes or { }) do
			if ascendId ~= 0 and type(a) == "table" then
				list[#list + 1] = obj({
					class_id = classId, id = ascendId, key = a.id or a.name, name = a.name, internal = a.internalId,
					class = class.name,
				})
			end
		end
	end
	return list
end

-- A tree's drawing (`list`: the passives drawn, by id): each passive's place, kind, name, stats and pictures, and the
-- lines between them; `orbit` (not 0) draws a line as an arc of that orbit's radius, its sign the side it bends to.
-- The pictures are in PoB's TreeData folder: `sheets` says where each one is.
local function treeDrawing(tree, list, version)
	local nodes, edges, seen = arr(), arr(), { }
	local more, moreSeen = arr(), { }
	local function drawn(node)
		return node and NODE_KINDS[node.type] and num(node.x) and num(node.y)
	end
	for id in pairs(list) do
		local node = tree.nodes[id]
		if drawn(node) then
			local classes
			if node.classesStart then
				classes = arr()
				for i, name in ipairs(node.classesStart) do
					classes[i] = name
				end
			end
			local size = node.targetSize or { }
			nodes[#nodes + 1] = obj({
				id = id, x = node.x, y = node.y, kind = NODE_KINDS[node.type], name = clean(node.dn),
				stats = lines(node.sd), ascendancy = node.ascendancyName, attribute = node.isAttribute or nil,
				classes = classes, icon = ICONS[node.type] and type(node.icon) == "string" and node.icon or nil,
				frames = nodeFrames(tree, node), size = num(size.width),
				frame_size = size.overlay and num(size.overlay.width) or nil,
			})
			-- The icons a choice gives it (an attribute picked).
			for _, option in pairs(node.isAttribute and node.options or { }) do
				local icon = rawget(option, "icon")
				if type(icon) == "string" and not moreSeen[icon] then
					moreSeen[icon] = true
					more[#more + 1] = icon
				end
			end
			for _, connection in ipairs(node.connections or { }) do
				local other = list[connection.id] and tree.nodes[connection.id]
				local key = math.min(id, connection.id) .. ":" .. math.max(id, connection.id)
				-- Lines PoB draws: not to a class start, not between the tree and an ascendancy.
				if drawn(other) and other.id ~= id and not seen[key] and node.ascendancyName == other.ascendancyName
					and not node.classesStart and not other.classesStart then
					seen[key] = true
					edges[#edges + 1] = arr({ id, other.id, connection.orbit or 0 })
				end
			end
		end
	end
	local radii = arr()
	for i, radius in ipairs(tree.orbitRadii) do
		radii[i] = radius * tree.scaleImage
	end
	return obj({
		version = version, nodes = nodes, edges = edges, radii = radii,
		folder = "TreeData/" .. tostring(tree.treeVersion), sheets = artSheets(tree), more_icons = more,
		ascendancies = ascendancyList(tree),
	})
end

-- The build's tree drawn.
function commands.tree()
	needBuild()
	local spec = build.spec
	return treeDrawing(spec.tree, spec.nodes, spec.treeVersion)
end

-- A tree version's drawing, no build needed (a build guide's): PoB's latest for a version it doesn't have.
function commands.tree_of(p)
	local version = p.version
	if type(version) ~= "string" or not isValueInTable(treeVersionList, version) then
		version = latestTreeVersion
	end
	local tree = main:LoadTree(version)
	if not tree then
		error("no passive tree " .. tostring(version))
	end
	return treeDrawing(tree, tree.nodes, version)
end

-- The passives allocated, each with its points (0: the tree's, 1 to 3: a weapon set's). Not those an item allocates.
local function allocList(spec)
	local list = arr()
	for id, node in pairs(spec.allocNodes) do
		if spec.nodes[id] and not (node.isGrantedPassive and node.isFreeAllocate) then
			list[#list + 1] = arr({ id, node.allocMode or 0 })
		end
	end
	return list
end

-- Whether an item allocates a passive (an amulet's anointment: "Allocates ..."): PoB adds those as it calculates the
-- build, not in the tree.
local function granted(id)
	local env = build.calcsTab.mainEnv
	return env and env.grantedPassives and env.grantedPassives[id] or false
end

-- The passives items allocate and the tree doesn't.
local function grantedList(spec)
	local list = arr()
	local env = build.calcsTab.mainEnv
	for id in pairs(env and env.grantedPassives or { }) do
		local node = spec.nodes[id]
		if node and (not node.alloc or (node.isGrantedPassive and node.isFreeAllocate)) then
			list[#list + 1] = id
		end
	end
	return list
end

-- The tree now (Pover's changes in): the passives allocated, the build's own when they differ, the way to each
-- passive not allocated (the next passive on it, 0 when it touches the tree), the passives only each allocated one
-- connects, the attributes picked, the jewels, and the points used.
function commands.tree_state()
	needBuild()
	local spec = build.spec
	local own
	if state.treeEdited and state.tree then
		own = arr()
		local undo = state.tree.undo
		for _, id in ipairs(undo.hashList) do
			if spec.nodes[id] then
				own[#own + 1] = arr({ id, undo.weaponSets[id] or 0 })
			end
		end
	end
	local paths, depends = arr(), arr()
	for id, node in pairs(spec.nodes) do
		if node.alloc then
			if node.depends and #node.depends > 1 then
				local list = arr({ id })
				for _, other in ipairs(node.depends) do
					if other ~= node then
						list[#list + 1] = other.id
					end
				end
				depends[#depends + 1] = list
			end
		elseif node.path and #node.path > 0 and node.path[1] == node then
			paths[#paths + 1] = arr({ id, node.path[2] and node.path[2].id or 0 })
		end
	end
	local attributes, icons = arr(), arr()
	for id, node in pairs(spec.hashOverrides or { }) do
		if node.isAttribute and spec.nodes[id] then
			attributes[#attributes + 1] = arr({ id, clean(node.dn), lines(node.sd) })
			if type(node.icon) == "string" then
				icons[#icons + 1] = arr({ id, node.icon })
			end
		end
	end
	local sockets, jewels = arr(), arr()
	local ddsMap, spriteMap = spec.tree.ddsMap or { }, spec.tree.spriteMap or { }
	for id, itemId in pairs(spec.jewels) do
		local item = build.itemsTab.items[itemId]
		if item and spec.nodes[id] then
			sockets[#sockets + 1] = arr({ id, clean(item.name) })
			-- Its picture in the socket, as PoB picks it: a unique's own, else its base's.
			local own = item.title and (ddsMap[item.title] or spriteMap[item.title])
			local art = item.rarity == "UNIQUE" and own and item.title or item.baseName
			if type(art) == "string" then
				jewels[#jewels + 1] = arr({ id, art })
			end
		end
	end
	local used, asc, _, _, set1, set2, set3 = spec:CountAllocNodes()
	set3 = set3 or 0
	-- A passive allocated for every weapon set is paid once: only the most used set takes the tree's points.
	local shared = set1 + set2 + set3 - math.max(set1, set2, set3)
	local output = build.calcsTab.mainOutput or { }
	local sets = build.maxWeaponSets or 0
	return obj({
		version = spec.treeVersion,
		title = clean(spec.title) or "Default",
		class = spec.curClassName,
		ascendancy = spec.curAscendClassBaseName,
		secondary = spec.curSecondaryAscendClass and spec.curSecondaryAscendClass.id or nil,
		alloc = allocList(spec),
		granted = grantedList(spec),
		own = own,
		paths = paths,
		depends = depends,
		attributes = attributes,
		icons = icons,
		sockets = sockets,
		jewels = jewels,
		points = obj({
			used = used - shared, max = 99 + sets + (output.ExtraPoints or 0),
			set1 = set1, set2 = set2, set3 = set3, set_max = sets + (output.PassivePointsToWeaponSetPoints or 0),
			ascendancy = asc, ascendancy_max = 8,
		}),
	})
end

local function treeNode(id)
	local node = build.spec.nodes[tonumber(id) or 0]
	if not node then
		error("no passive " .. tostring(id))
	end
	return node
end

-- Keystones and jewel sockets only ever take the tree's points.
local function global(node)
	return node.type == "Keystone" or node.type == "Socket" or node.containJewelSocket
end

-- One passive change: { kind = "alloc", node, mode, attribute } allocates a passive with the way to it (`mode`: 0 the
-- tree's points, 1 to 3 a weapon set's; `attribute`: "str", "dex" or "int", what attribute passives on the way take);
-- "refund" takes a passive back with those only it connects; "attribute" switches an attribute passive's attribute.
local function applyPassive(e)
	local spec = build.spec
	local node = treeNode(e.node)
	local attribute = ATTRIBUTES[e.attribute]
	if e.kind == "alloc" then
		if node.alloc then
			return
		end
		local mode = tonumber(e.mode) or 0
		if mode > 0 and global(node) then
			error("keystones and jewel sockets take the tree's points, not a weapon set's")
		end
		if not node.path or (node.ascendancyName and node.ascendancyName ~= spec.curAscendClassBaseName
			and not (spec.curSecondaryAscendClass and node.ascendancyName == spec.curSecondaryAscendClass.id)) then
			error((clean(node.dn) or "this passive") .. " can't be reached from your tree")
		end
		spec.allocMode = (mode >= 1 and mode <= weaponSetCount()) and mode or 0
		spec.attributeIndex = attribute or spec.attributeIndex
		if node.isAttribute then
			spec:SwitchAttributeNode(node.id, spec.attributeIndex or 1)
		end
		local ok, err = pcall(spec.AllocNode, spec, node)
		spec.allocMode = 0
		if not ok then
			error(err, 0)
		end
	elseif e.kind == "refund" then
		if not node.alloc then
			return
		end
		if node.type == "ClassStart" or node.type == "AscendClassStart" then
			error("a class start can't be refunded")
		end
		if node.isAttribute then
			spec.hashOverrides[node.id] = nil
		end
		spec:DeallocNode(node)
	elseif e.kind == "attribute" then
		if not node.alloc or not node.isAttribute or not attribute then
			error("not an attribute passive")
		end
		spec.attributeIndex = attribute
		spec:SwitchAttributeNode(node.id, attribute)
		spec:BuildAllDependsAndPaths()
	else
		error("unknown passive change " .. tostring(e.kind))
	end
end

-- The tree's own passives with Pover's changes (p.edits, in order; none: the tree's own), the build not calculated
-- yet. A change that fails leaves the tree's own passives, and its error goes up.
local function planPassives(p)
	needBuild()
	local edits = type(p.edits) == "table" and p.edits or { }
	keepTree()
	restoreTree()
	local ok, err = pcall(function()
		for _, e in ipairs(edits) do
			applyPassive(e)
		end
	end)
	if not ok then
		restoreTree()
	end
	state.treeEdited = ok and #edits > 0
	state.base = nil
	build.buildFlag = true
	if not ok then
		error(err, 0)
	end
end

-- Pover's passive changes in, and the new numbers.
function commands.passives(p)
	needBuild()
	local ok, err = pcall(planPassives, p)
	recalc()
	if not ok then
		error(err, 0)
	end
	return summary()
end

-- Pover's passive changes in, answering the tree at once: "summary" calculates the build after, so the tree shows
-- a change without waiting for the numbers.
function commands.plan_passives(p)
	planPassives(p)
	return commands.tree_state()
end

-- Sets the enemy of a context in PoB's config without calculating the build again (for PoB's calculator).
local function useEnemy(context)
	local value = context == "map" and "None" or state.boss
	local config = build.configTab
	config.input.enemyIsBoss = value
	local control = config.varControls and config.varControls.enemyIsBoss
	if control then
		control:SelByValue(value, "val")
	end
	config:BuildModList()
end

-- `fn(calcFunc, base)` against a context's enemy, `base` PoB's numbers there; the build's calculation stays as it was.
local function inContext(context, fn)
	useEnemy(context)
	local ok, result = pcall(function()
		local calcFunc = build.calcsTab:GetMiscCalculator()
		state.base = state.base or { }
		state.base[context] = state.base[context] or calcFunc(nil, false)
		return fn(calcFunc, state.base[context])
	end)
	if state.context then
		useEnemy(state.context)
	end
	if not ok then
		error(result, 0)
	end
	return result
end

-- An attribute passive as it is with an attribute picked, for PoB's calculator (the tree isn't changed).
local function withAttribute(spec, node, index)
	local copy = copyTableSafe(spec.tree.nodes[node.id], false, true)
	local option = copy.options and copy.options[index]
	if not option then
		return node
	end
	spec:ReplaceNode(copy, option)
	spec.tree:ProcessStats(copy)
	return copy
end

-- A passive tried without keeping it (p.node; p.mode, p.attribute as for "alloc"): allocated with the way to it, or,
-- allocated, refunded with those only it connects; one an item allocates, without it (as PoB's tooltip does). The
-- numbers before and after as an item's comparison, and the passives it takes or gives back.
function commands.try_passive(p)
	needBuild()
	local spec = build.spec
	local node = treeNode(p.node)
	local mode = tonumber(p.mode) or 0
	local index = ATTRIBUTES[p.attribute] or spec.attributeIndex or 1
	local list, ids, override = { }, arr(), nil
	local moved = { }
	if granted(node.id) and (not node.alloc or (node.isGrantedPassive and node.isFreeAllocate)) then
		override = { removeNodes = { [node.id] = true } }
	elseif node.alloc then
		for _, other in ipairs(node.depends or { node }) do
			list[other] = true
			ids[#ids + 1] = other.id
		end
		override = { removeNodes = list }
	else
		if not node.path then
			error((clean(node.dn) or "this passive") .. " can't be reached from your tree")
		end
		spec.allocMode = (mode == 1 or mode == 2) and not global(node) and mode or 0
		local ok, path = pcall(spec.GetEffectiveAllocationPath, spec, node)
		spec.allocMode = 0
		if not ok or not path then
			error((clean(node.dn) or "this passive") .. " can't be reached from your tree")
		end
		for _, other in ipairs(path) do
			local entry = other.isAttribute and not other.alloc and withAttribute(spec, other, index) or other
			if not other.alloc then
				moved[#moved + 1] = { node = entry, mode = entry.allocMode }
				entry.allocMode = (node.ascendancyName or global(other)) and 0 or (mode == 1 or mode == 2) and mode or 0
			end
			list[entry] = true
			ids[#ids + 1] = other.id
		end
		override = { addNodes = list }
	end
	local result = obj({ slot = "", label = clean(node.dn) or "", nodes = ids })
	local ok, err = pcall(function()
		for _, context in ipairs(contexts()) do
			inContext(context, function(calcFunc, base)
				local output = calcFunc(override, false)
				result[context] = obj({ before = pick(base), after = pick(output) })
				result[context .. "_changes"] = changes(base, output)
			end)
		end
	end)
	for _, m in ipairs(moved) do
		m.node.allocMode = m.mode
	end
	if not ok then
		error(err, 0)
	end
	return result
end

local function compose(node)
	local text, err = common.xml.ComposeXML(node)
	if not text then
		error(err or "Path of Building could not write the sets")
	end
	return (text:gsub("^<%?xml[^\n]*\n", ""))
end

-- Pover's changes, to write over the build's own in its file: the items (`items`, PoB's <Items>, each item set with
-- the weapon set the file had), the tree shown (`spec`, PoB's <Spec>, at `spec_index` in the tree list) and the skill
-- set shown (`skill_set`, PoB's <SkillSet> of id `skill_set_id`). Only what Pover changed.
function commands.save_build()
	needBuild()
	local out = obj()
	if state.itemsEdited then
		local tab = build.itemsTab
		local picked = { }
		for id, set in pairs(tab.itemSets) do
			picked[id] = { set.weaponSet, set.useSecondWeaponSet }
			local file = state.weaponSets and state.weaponSets[id]
			if file then
				set.weaponSet, set.useSecondWeaponSet = file[1], file[2]
			end
		end
		local node = { elem = "Items" }
		local ok, err = pcall(tab.Save, tab, node)
		for id, set in pairs(tab.itemSets) do
			set.weaponSet, set.useSecondWeaponSet = picked[id][1], picked[id][2]
		end
		if not ok then
			error(err, 0)
		end
		out.items = compose(node)
	end
	if state.treeEdited then
		local node = { elem = "Spec" }
		build.spec:Save(node)
		out.spec = compose(node)
		out.spec_index = build.treeTab.activeSpec
	end
	if state.edited then
		local tab = build.skillsTab
		local saved = { elem = "Skills" }
		tab:Save(saved)
		for _, child in ipairs(saved) do
			if child.elem == "SkillSet" and child.attrib.id == tostring(tab.activeSkillSetId) then
				out.skill_set = compose(child)
				out.skill_set_id = tab.activeSkillSetId
			end
		end
	end
	return out
end

-- The build as PoB would save it (with the gems and passives changed in Pover and the boss picked), for a build code.
function commands.export()
	needBuild()
	setContext("boss")
	local view = build.viewMode
	build.viewMode = state.viewMode or "TREE"
	local ok, xml = pcall(build.SaveDB, build, "code")
	build.viewMode = view
	if not ok or type(xml) ~= "string" or xml == "" then
		error("Path of Building could not write the build")
	end
	return obj({ xml = xml })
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
