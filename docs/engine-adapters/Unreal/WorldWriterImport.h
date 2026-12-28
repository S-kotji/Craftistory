#pragma once
#include "CoreMinimal.h"
#include "Dom/JsonObject.h"

// Plain C++ helper: copy into a C++ game module; no plugin or UHT registration.
struct FWorldWriterImport
{
    static bool TryLoadFile(const FString& Path, TSharedPtr<FJsonObject>& Data, FString& Error);
    static bool TryParse(const FString& Text, TSharedPtr<FJsonObject>& Data, FString& Error);
};
