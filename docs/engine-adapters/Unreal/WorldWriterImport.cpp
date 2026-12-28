#include "WorldWriterImport.h"
#include "Dom/JsonValue.h"
#include "HAL/FileManager.h"
#include "Misc/FileHelper.h"
#include "Serialization/JsonReader.h"
#include "Serialization/JsonSerializer.h"

namespace {
    constexpr int64 MaxBytes = 64 * 1024 * 1024;
    using FIndex = TMap<FString, TSharedPtr<FJsonObject>>;
    bool Fail(FString& Error, const FString& Message) { Error = Message; return false; }

    bool Index(const FJsonObject& Scope, const FString& Key, FIndex& Out, FString& Error)
    {
        const TArray<TSharedPtr<FJsonValue>>* Array = nullptr;
        if (!Scope.TryGetArrayField(Key, Array) || !Array) return Fail(Error, Key + TEXT(": expected array"));
        for (const auto& Value : *Array) {
            if (!Value.IsValid() || Value->Type != EJson::Object) return Fail(Error, Key + TEXT(": expected object"));
            const auto Item = Value->AsObject();
            const auto* Id = Item->Values.Find(TEXT("id"));
            if (!Id || !Id->IsValid() || (*Id)->Type != EJson::String || (*Id)->AsString().IsEmpty() || Out.Contains((*Id)->AsString()))
                return Fail(Error, Key + TEXT(": missing or duplicate string ID"));
            Out.Add((*Id)->AsString(), Item);
        }
        return true;
    }

    bool Ref(const FJsonObject& Item, const TCHAR* Key, const FIndex& Ids, FString& Error, bool Nullable = false)
    {
        const auto* Id = Item.Values.Find(Key);
        if (Id && Id->IsValid()) {
            if (Nullable && (*Id)->Type == EJson::Null) return true;
            if ((*Id)->Type == EJson::String && Ids.Contains((*Id)->AsString())) return true;
        }
        return Fail(Error, TEXT("Invalid reference: ") + FString(Key));
    }

    bool Validate(const FJsonObject& Root, FString& Error)
    {
        FIndex Pages, Categories, Objects, Boards, Maps, Assets;
        if (!Index(Root, TEXT("pages"), Pages, Error) || !Index(Root, TEXT("categories"), Categories, Error) ||
            !Index(Root, TEXT("world_objects"), Objects, Error) || !Index(Root, TEXT("boards"), Boards, Error) ||
            !Index(Root, TEXT("maps"), Maps, Error) || !Index(Root, TEXT("assets"), Assets, Error)) return false;
        for (const auto& Pair : Pages) {
            const auto& P = *Pair.Value;
            if (!Ref(P, TEXT("parent_id"), Pages, Error, true) || !Ref(P, TEXT("board_id"), Boards, Error, true)
                || !Ref(P, TEXT("map_id"), Maps, Error, true)) return false;
        }
        for (const auto& Pair : Objects) {
            const auto& O = *Pair.Value;
            if (!Ref(O, TEXT("category_id"), Categories, Error) || !Ref(O, TEXT("image_asset_id"), Assets, Error, true)) return false;
        }
        for (const auto& Pair : Boards) {
            FIndex Cards, Connections, Variables;
            if (!Index(*Pair.Value, TEXT("cards"), Cards, Error) || !Index(*Pair.Value, TEXT("connections"), Connections, Error) ||
                !Index(*Pair.Value, TEXT("variables"), Variables, Error)) return false;
            for (const auto& C : Cards)
                if (!Ref(*C.Value, TEXT("linked_object_id"), Objects, Error, true)) return false;
            for (const auto& C : Connections)
                if (!Ref(*C.Value, TEXT("source_card_id"), Cards, Error) || !Ref(*C.Value, TEXT("target_card_id"), Cards, Error)) return false;
        }
        for (const auto& Pair : Maps) {
            const auto& M = *Pair.Value;
            if (!Ref(M, TEXT("page_id"), Pages, Error, Pair.Key == TEXT("legacy")) || !Ref(M, TEXT("background_asset_id"), Assets, Error, true)) return false;
            FIndex Markers, Routes;
            if (!Index(M, TEXT("markers"), Markers, Error) || !Index(M, TEXT("routes"), Routes, Error)) return false;
            for (const auto& Marker : Markers) {
                if (!Ref(*Marker.Value, TEXT("image_asset_id"), Assets, Error, true)) return false;
                if (Marker.Value->Values.Contains(TEXT("world_object_id")) && !Ref(*Marker.Value, TEXT("world_object_id"), Objects, Error)) return false;
            }
            for (const auto& R : Routes)
                if (!Ref(*R.Value, TEXT("source_id"), Markers, Error) || !Ref(*R.Value, TEXT("target_id"), Markers, Error) ||
                    !Ref(*R.Value, TEXT("world_object_id"), Objects, Error, true)) return false;
        }
        return true;
    }
}

bool FWorldWriterImport::TryLoadFile(const FString& Path, TSharedPtr<FJsonObject>& Data, FString& Error)
{
    Data.Reset(); Error.Reset();
    const int64 Size = IFileManager::Get().FileSize(*Path);
    if (Size < 0 || Size > MaxBytes) return Fail(Error, TEXT("Missing file or input exceeds 64 MiB"));
    FString Text;
    if (!FFileHelper::LoadFileToString(Text, *Path)) return Fail(Error, TEXT("Cannot read input"));
    return TryParse(Text, Data, Error);
}

bool FWorldWriterImport::TryParse(const FString& Text, TSharedPtr<FJsonObject>& Data, FString& Error)
{
    Data.Reset(); Error.Reset();
    if (Text.Len() > MaxBytes || FTCHARToUTF8(*Text).Length() > MaxBytes) return Fail(Error, TEXT("Input exceeds 64 MiB"));
    TSharedPtr<FJsonObject> Root;
    const auto Reader = TJsonReaderFactory<>::Create(Text);
    if (!FJsonSerializer::Deserialize(Reader, Root) || !Root.IsValid()) return Fail(Error, TEXT("Malformed JSON"));
    const auto* Format = Root->Values.Find(TEXT("format"));
    const auto* Version = Root->Values.Find(TEXT("schema_version"));
    if (!Format || !Format->IsValid() || (*Format)->Type != EJson::String || (*Format)->AsString() != TEXT("worldwriter-game") ||
        !Version || !Version->IsValid() || (*Version)->Type != EJson::Number || (*Version)->AsNumber() != 1.0)
        return Fail(Error, TEXT("Unsupported WorldWriter format/version"));
    if (!Validate(*Root, Error)) return false;
    Data = Root;
    return true;
}
