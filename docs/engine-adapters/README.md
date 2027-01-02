# Craftistory — импорт игровых данных, схема 1

Имена классов адаптеров и формат данных WorldWriter сохранены для совместимости.

Это небольшой исходный комплект для интеграции экспортированного JSON в игру, а не полноценный игровой движок, редактор уровней или законченный плагин. Читает данные проекта: страницы (HTML и обычный текст), категории, объекты мира, доски (карточки, связи, переменные), карты (метки, маршруты), ссылки на изображения. Бинарные изображения не входят в JSON; ссылка `worldwriter-asset://ID` — только идентификатор. HTML, extra_json, сценарии и значения переменных остаются данными. Импортёры не выполняют их и не загружают внешние файлы/URL из документа.

Сохранённая строка ID — неизменяемый ключ, не число. Связи используют ID внутри своей доски или карты, а не название или позицию. Импорт проверяет формат и версию, обязательные массивы, непустые уникальные строковые ID и ссылки на существующие записи, включая ссылки на изображения. Повреждённые или устаревшие ссылки сообщаются как ошибка. Это проверка ссылочной целостности, не валидация всех смысловых полей и не проигрыватель сюжета. Лимит загрузки — 64 МиБ; больше не принимается.

## Godot 4

1. Скопируйте `Godot/WorldWriterImport.gd` и экспортированный JSON в ваш проект.
2. Из GDScript:

```gdscript
const WorldWriter = preload("res://WorldWriterImport.gd")

func _ready():
    var result := WorldWriter.load_file("res://story.json")
    if result.ok:
        print(result.data.pages)
        print(result.data.boards)
    else:
        push_error(result.error)
```

Отдельный проект для проверки (структуру папок комплекта не менять):

```sh
godot --headless --audio-driver Dummy --path Godot --script res://smoke.gd
```

Проверен в Godot 4.8 stable, Linux headless: чтение примера, Unicode, строковые ID больше 2^53, карточки и маршрут, отказ при неверной версии, дубликате ID, числовом ID, отсутствующем массиве, битых ссылках страницы, карточки, связи, маршрута, изображения, повреждённом JSON и отсутствующем файле.

## Unity

1. В Package Manager добавьте официальный пакет `com.unity.nuget.newtonsoft-json` по имени (совместимую версию под ваш редактор).
2. Скопируйте `Unity/WorldWriterImport.cs` в Assets/Scripts, JSON — в выбранную папку, например Assets/StreamingAssets для настольного проекта.
3. Вызовите из MonoBehaviour:

```csharp
var path = System.IO.Path.Combine(Application.streamingAssetsPath, "story.json");
if (WorldWriterImport.TryLoadFile(path, out var data, out var error))
    Debug.Log(data["boards"].Count());
else
    Debug.LogError(error);
```

В примере для подсчёта используйте `using System.Linq;`. Для платформ, где StreamingAssets — URL (например Android/WebGL), передайте уже полученный текст в `TryParse`, не используйте файловый метод. Результат — JObject с целым документом, без потери произвольных полей. Пакет Newtonsoft выбран для проверки реальных JSON-типов, сохранения произвольных полей и отсутствия неявного преобразования числового ID в строку. Код предоставлен исходником; **в Unity не компилировался и не запускался**.

## Unreal Engine 5

1. Используйте C++ проект. Скопируйте `Unreal/WorldWriterImport.h` и `WorldWriterImport.cpp` в исходники своего игрового C++ модуля.
2. Добавьте `"Json"` в `PrivateDependencyModuleNames` в соответствующем `*.Build.cs` (в PublicDependencyModuleNames, если публичный заголовок модуля его использует).
3. Вызовите из C++:

```cpp
#include "WorldWriterImport.h"
#include "Misc/Paths.h"

TSharedPtr<FJsonObject> Data;
FString Error;
if (FWorldWriterImport::TryLoadFile(FPaths::ProjectDir() / TEXT("story.json"), Data, Error))
{
    UE_LOG(LogTemp, Display, TEXT("WorldWriter: %d boards"), Data->GetArrayField(TEXT("boards")).Num());
}
else
{
    UE_LOG(LogTemp, Error, TEXT("%s"), *Error);
}
```

Поместите JSON в корень проекта для такого теста в редакторе; для packaged game настройте размещение файлов самостоятельно либо передайте текст в `TryParse`. Использует штатный Json-модуль без дополнительных плагинов. Это C++ helper, не Blueprint-плагин. **Сборка и запуск в Unreal Engine не проверены**.

## Пример

`Example/story.json` — вымышленная «Лунная библиотека»: сцена, диалог, выбор, финал; персонаж, страница, карта с двумя метками и маршрутом. Один идентификатор страницы больше диапазона точных JSON-чисел, поэтому именно строковый ID обязателен. Изображение представлено идентификатором, без бинарника.

Документы API:
- [Godot JSON](https://docs.godotengine.org/en/4.3/classes/class_json.html), [FileAccess](https://docs.godotengine.org/en/4.4/classes/class_fileaccess.html)
- [Unity JSON serialization](https://docs.unity3d.com/Manual/JSONSerialization.html), [official Newtonsoft package](https://docs.unity3d.com/Packages/com.unity.nuget.newtonsoft-json@3.2/manual/index.html)
- [Unreal FJsonSerializer](https://dev.epicgames.com/documentation/unreal-engine/API/Runtime/Json/Serialization/FJsonSerializer), [FJsonObject](https://dev.epicgames.com/documentation/unreal-engine/API/Runtime/Json/Dom/FJsonObject).
